use std::collections::HashMap;
use std::path::Path;

use rayon::prelude::*;
use tracing::info;

use crate::error::{NovelError, NovelResult};
use crate::markdown::MarkdownProcessor;
use crate::model::navigation::{NavItem, PageLink, SidebarItem};
use crate::model::page::PageData;
use crate::plugin::{
    NavigationInputs, PageInputs, ParsedPage, Plugin, PluginStage, ScopeInputs, invoke,
};
use crate::post_process::{ListPage, TermsPage, generated_pages};
use crate::routing::scan_routes;
use crate::sidebar::{generate_nav, generate_sidebar};
use crate::source::DocsSource;
use crate::typst_processor::TypstProcessor;
use crate::util::{safe_join_relative, title_case};

/// Internal build result
pub(crate) struct BuildResult {
    pub embedded_files: Vec<std::path::PathBuf>,
    pub pages: Vec<PageData>,
    pub list_pages: Vec<ListPage>,
    pub terms_pages: Vec<TermsPage>,
    pub nav: Vec<NavItem>,
    pub sidebar: HashMap<String, Vec<SidebarItem>>,
}

/// Build all documentation pages (called by `Novel::build()` implementations).
///
/// `project_root` is `Some` for filesystem-backed builds (enables file-embed
/// resolution) and `None` for embed-backed builds.
pub(crate) fn build_pages(
    source: &DocsSource<'_>,
    build_scope: &crate::scope::BuildScope<'_>,
    project_root: Option<&Path>,
    source_root: Option<&Path>,
    plugins: &[Box<dyn Plugin>],
) -> NovelResult<BuildResult> {
    let config = &build_scope.config;
    let scope = ScopeInputs {
        version: build_scope.version.map(|v| v.code.as_str()),
        locale: build_scope.locale.map(|l| l.code.as_str()),
        source_prefix: &source.prefix,
    };
    let content_plugins: Vec<_> = plugins
        .iter()
        .filter_map(|p| p.content().map(|hook| (p.as_ref(), hook)))
        .collect();
    for &(plugin, hook) in &content_plugins {
        invoke(
            plugin,
            PluginStage::Scope,
            Some(&scope),
            None,
            hook.on_scope(scope, config),
        )?;
    }
    let custom_directives: Vec<_> = content_plugins
        .iter()
        .flat_map(|(_, hook)| hook.container_directives())
        .collect();

    let syntax_theme = config.markdown.syntax_theme.clone();
    let md_processor = MarkdownProcessor::new(project_root)
        .with_source_root(source_root)
        .with_line_numbers(config.markdown.show_line_numbers)
        .with_wrap_code(config.markdown.default_wrap_code)
        .with_summary_separator(config.content.summary_separator.clone())
        .with_math(config.markdown.math)
        .with_mermaid(config.markdown.mermaid)
        .with_syntax_theme(syntax_theme)
        .with_custom_directives(custom_directives);

    // Typst processor (only for filesystem-backed builds)
    let typst_processor = source_root.map(TypstProcessor::new);

    // Check typst CLI availability once if there are .typ files
    info!("Scanning routes...");
    let files = &source.files;
    let routes = scan_routes(files, source_root)?;
    info!("Found {} routes", routes.len());

    if let Some(route) = routes.iter().find(|r| r.relative_path.ends_with(".typ")) {
        if typst_processor.is_none() {
            return Err(NovelError::Build(format!(
                "{}: Typst compilation requires a filesystem source",
                route.relative_path
            )));
        }
        if !TypstProcessor::is_available() {
            return Err(NovelError::Build(format!(
                "{}: Typst CLI is unavailable. Install typst: https://typst.app",
                route.relative_path
            )));
        }
    }

    // Read all file contents sequentially (I/O bound)
    let mut route_contents = Vec::new();
    let mut read_failures = Vec::new();
    for route in routes {
        match source.read_to_string(&route.relative_path) {
            Ok(content) => route_contents.push((route, content)),
            Err(e) => read_failures.push(format!("{}: {}", route.relative_path, e)),
        }
    }

    if !read_failures.is_empty() {
        return Err(NovelError::Build(format!(
            "Failed to read {} page(s): {}",
            read_failures.len(),
            read_failures.join("; ")
        )));
    }

    info!("Processing {} pages in parallel...", route_contents.len());

    // Process all pages in parallel (CPU bound). `into_par_iter` consumes
    // `route_contents` so each `(route, content)` can be moved into the
    // closure without extra clones (T-PERF-2).
    let mut pages: Vec<ParsedPage> = route_contents
        .into_par_iter()
        .map(|(mut route, content)| {
            route.locale = scope.locale.map(str::to_owned);
            route.version = scope.version.map(str::to_owned);
            // `relative_path` is kept as an owned String so it remains
            // usable for error reporting after `route` is moved into the
            // per-branch calls below.
            let relative_path = route.relative_path.clone();
            let is_typst = relative_path.ends_with(".typ");
            let key = scope.source_key(&relative_path);

            let page_result = if is_typst {
                // Typst processing — no markdown plugin transforms
                typst_processor
                    .as_ref()
                    .expect("typst_processor must exist for .typ files")
                    .process_file(&content, route)
            } else {
                // Markdown processing with plugin transforms. `content` is
                // moved through the hooks, eliminating the previous clone.
                let file_path = Path::new(&relative_path);
                let markdown_source = std::sync::Arc::from(content.as_str());
                let mut transformed = content;
                for &(plugin, hook) in &content_plugins {
                    transformed = invoke(
                        plugin,
                        PluginStage::Markdown,
                        Some(&scope),
                        Some(&key),
                        hook.transform_markdown(transformed, &key, scope),
                    )?;
                }
                md_processor
                    .process_string(&transformed, file_path, route)
                    .map(|mut page| {
                        page.markdown_source = Some(markdown_source);
                        page
                    })
            };

            let mut page = page_result.map_err(|e| NovelError::Build(format!("{key}: {e}")))?;
            for &(plugin, hook) in &content_plugins {
                if let Some(html) = invoke(
                    plugin,
                    PluginStage::Html,
                    Some(&scope),
                    Some(&key),
                    hook.transform_html(&page, scope),
                )? {
                    page.content_html = html;
                }
            }
            Ok(page)
        })
        .collect::<NovelResult<_>>()?;

    let collections = crate::content::discover_collections(source, files)?;
    let now = time::OffsetDateTime::now_utc();
    let mut hidden_routes = std::collections::HashSet::new();
    let mut retain_published = |page: &mut ParsedPage| {
        let group = crate::content::collection_for_page(&page.route.route_path, &collections);
        if crate::content::is_published(&page.frontmatter, &config.content, now)
            && group.is_none_or(|(_, collection)| collection.config.publish)
        {
            if let Some((_, collection)) = group {
                page.frontmatter
                    .layout
                    .get_or_insert_with(|| collection.config.layout.clone());
            }
            true
        } else {
            hidden_routes.insert(page.route.route_path.trim_end_matches('/').to_owned());
            false
        }
    };
    pages.retain_mut(&mut retain_published);
    let input = PageInputs {
        scope,
        config,
        pages: &pages,
        project_root,
    };
    let mut virtual_pages = Vec::new();
    for &(plugin, hook) in &content_plugins {
        for virtual_page in invoke(
            plugin,
            PluginStage::GeneratePages,
            Some(&scope),
            None,
            hook.generate_pages(&input),
        )? {
            let mut page = invoke(
                plugin,
                PluginStage::GeneratePages,
                Some(&scope),
                None,
                virtual_page.into_parsed(),
            )?;
            page.route.locale = scope.locale.map(str::to_owned);
            page.route.version = scope.version.map(str::to_owned);
            if retain_published(&mut page) {
                virtual_pages.push(page);
            }
        }
    }
    pages.extend(virtual_pages);
    let embedded_files = pages
        .iter_mut()
        .flat_map(|page| std::mem::take(&mut page.embedded_files))
        .collect();
    let mut pages: Vec<_> = pages
        .into_iter()
        .map(|page| {
            hidden_routes.remove(page.route.route_path.trim_end_matches('/'));
            let collection =
                crate::content::collection_for_page(&page.route.route_path, &collections)
                    .map(|(name, _)| name.clone());
            page.into_page(collection)
        })
        .collect();

    // Sort by route path for deterministic ordering
    pages.sort_by(|a, b| a.route.route_path.cmp(&b.route.route_path));

    // Compute breadcrumbs for each page
    compute_breadcrumbs(&mut pages, &collections, &config.pagination);

    set_prev_next_links(&mut pages);

    let mut nav = if config.theme.nav.is_empty() {
        generate_nav(&pages, &collections, &config.pagination)
    } else {
        config.theme.nav.clone()
    };

    let mut sidebar = if config.theme.sidebar.is_empty() {
        generate_sidebar(source, &pages)?
    } else {
        config.theme.sidebar.clone()
    };

    if !hidden_routes.is_empty() {
        nav.retain(|item| !hidden_routes.contains(item.url.trim_end_matches('/')));
        for items in sidebar.values_mut() {
            remove_hidden_sidebar_links(items, &hidden_routes);
        }
    }

    let navigation = NavigationInputs {
        scope,
        config,
        pages: &pages,
        project_root,
    };
    for plugin in plugins {
        if let Some(hook) = plugin.navigation() {
            invoke(
                plugin.as_ref(),
                PluginStage::Navigation,
                Some(&scope),
                None,
                hook.transform(&navigation, &mut nav, &mut sidebar),
            )?;
        }
    }

    let (list_pages, terms_pages) = generated_pages(config, &pages, &collections);

    Ok(BuildResult {
        embedded_files,
        pages,
        list_pages,
        terms_pages,
        nav,
        sidebar,
    })
}

// ---------------------------------------------------------------------------
// helpers used by lib.rs (BuiltSite)
// ---------------------------------------------------------------------------

/// Convert a route path to an output file path.
/// All pages use `<route>/index.html` for clean URLs.
pub(crate) fn route_to_file_path(
    output_dir: &Path,
    route_path: &str,
) -> std::io::Result<std::path::PathBuf> {
    if route_path == "/" {
        safe_join_relative(output_dir, Path::new("index.html"))
    } else {
        let trimmed = route_path.trim_matches('/');
        safe_join_relative(output_dir, Path::new(trimmed).join("index.html"))
    }
}

// ---------------------------------------------------------------------------
// internal helpers
// ---------------------------------------------------------------------------

fn remove_hidden_sidebar_links(
    items: &mut Vec<SidebarItem>,
    hidden: &std::collections::HashSet<String>,
) {
    items.retain_mut(|item| match item {
        SidebarItem::Link { url, .. } => !hidden.contains(url.trim_end_matches('/')),
        SidebarItem::Group { items, .. } => {
            remove_hidden_sidebar_links(items, hidden);
            !items.is_empty()
        }
        SidebarItem::Divider => true,
    });
}

fn set_prev_next_links(pages: &mut [PageData]) {
    let doc_indices: Vec<usize> = pages
        .iter()
        .enumerate()
        .filter(|(_, p)| !matches!(p.frontmatter.layout.as_deref(), Some("home") | Some("404")))
        .map(|(i, _)| i)
        .collect();

    for (pos, &idx) in doc_indices.iter().enumerate() {
        if pos > 0 {
            let prev_idx = doc_indices[pos - 1];
            pages[idx].prev_page = Some(PageLink {
                title: pages[prev_idx].title.clone(),
                url: pages[prev_idx].route.route_path.clone(),
            });
        }
        if pos + 1 < doc_indices.len() {
            let next_idx = doc_indices[pos + 1];
            pages[idx].next_page = Some(PageLink {
                title: pages[next_idx].title.clone(),
                url: pages[next_idx].route.route_path.clone(),
            });
        }
    }
}

/// Compute breadcrumbs for each page from its route path segments.
fn compute_breadcrumbs(
    pages: &mut [PageData],
    collections: &HashMap<String, crate::content::Collection>,
    pagination: &crate::config::PaginationConfig,
) {
    // Build a map of route_path -> title for quick lookup
    let title_map: HashMap<String, String> = pages
        .iter()
        .map(|p| (p.route.route_path.clone(), p.title.clone()))
        .collect();

    for page in pages.iter_mut() {
        let route = &page.route.route_path;
        if route == "/" {
            continue;
        }

        let mut crumbs = vec![PageLink {
            title: "Home".to_string(),
            url: "/".to_string(),
        }];

        let trimmed = route.trim_matches('/');
        let segments: Vec<&str> = trimmed.split('/').collect();
        let mut path_acc = String::new();

        for (i, seg) in segments.iter().enumerate() {
            if i < segments.len() - 1 {
                // Intermediate directory
                path_acc.push('/');
                path_acc.push_str(seg);
                let dir_route = format!("{}/", path_acc);
                if let Some(title) = title_map.get(&dir_route) {
                    crumbs.push(PageLink {
                        title: title.clone(),
                        url: dir_route,
                    });
                } else if collections
                    .get(path_acc.trim_start_matches('/'))
                    .is_some_and(|c| c.config.publish)
                {
                    crumbs.push(PageLink {
                        title: title_case(seg),
                        url: crate::pagination::first_page_url(&dir_route, pagination),
                    });
                }
            } else {
                // Current page (no link needed, but included for display)
                crumbs.push(PageLink {
                    title: page.title.clone(),
                    url: route.clone(),
                });
            }
        }

        page.breadcrumbs = crumbs;
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::route_to_file_path;

    #[test]
    fn route_to_file_path_rejects_parent_segments() {
        assert!(route_to_file_path(Path::new("dist"), "/../secret").is_err());
        assert!(route_to_file_path(Path::new("dist"), "/guide/../../secret").is_err());
    }

    #[test]
    fn route_to_file_path_keeps_pages_under_output_dir() {
        assert_eq!(
            route_to_file_path(Path::new("dist"), "/guide/intro").unwrap(),
            Path::new("dist")
                .join("guide")
                .join("intro")
                .join("index.html")
        );
    }
}
