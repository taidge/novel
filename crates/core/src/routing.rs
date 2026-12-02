use std::path::Path;

use novel_shared::RouteMeta;

/// File extensions recognised as content pages.
const CONTENT_EXTENSIONS: &[&str] = &[".md", ".typ"];

/// Check whether a file path is a supported content file.
fn is_content_file(path: &str) -> bool {
    CONTENT_EXTENSIONS.iter().any(|ext| path.ends_with(ext))
}

/// Strip the content file extension from a path string.
fn strip_content_extension(path: &str) -> &str {
    for ext in CONTENT_EXTENSIONS {
        if let Some(stripped) = path.strip_suffix(ext) {
            return stripped;
        }
    }
    path
}

/// Scan the docs source and generate route metadata for all content files.
///
/// This function is purely structural — it walks `source.list_files()` and
/// constructs `RouteMeta` values. Source listing failures are surfaced
/// upstream by the source impl itself, not here, so the return type is a
/// plain `Vec` rather than a `Result`. (F8)
pub(crate) fn scan_routes(files: &[String]) -> Vec<RouteMeta> {
    let mut routes = Vec::new();

    for file_path in files {
        if !is_content_file(file_path) {
            continue;
        }

        let relative = file_path.replace('\\', "/");
        let route_path = file_path_to_route(Path::new(&relative));
        let page_name = Path::new(&relative)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("index")
            .to_string();

        routes.push(RouteMeta {
            route_path,
            absolute_path: relative.clone(),
            relative_path: relative,
            page_name,
            locale: None,
            version: None,
        });
    }

    // Sort routes for deterministic output
    routes.sort_by(|a, b| a.route_path.cmp(&b.route_path));

    routes
}

/// Convert a file path to a URL route path
///
/// Examples:
/// - `guide/intro.md` -> `/guide/intro`
/// - `guide/intro.typ` -> `/guide/intro`
/// - `guide/index.md` -> `/guide/`
/// - `index.md` -> `/`
pub(crate) fn file_path_to_route(relative_path: &Path) -> String {
    let path_str = relative_path.to_string_lossy().replace('\\', "/");

    let without_ext = strip_content_extension(&path_str);

    if without_ext == "index" {
        "/".to_string()
    } else if let Some(stripped) = without_ext.strip_suffix("/index") {
        format!("/{}/", stripped)
    } else {
        format!("/{}", without_ext)
    }
}

/// Resolve each public input asset against its configured output scope. The
/// source directory name can differ from a locale code or version prefix.
pub(crate) fn static_asset_routes(
    source: &dyn crate::source::DocsSource,
    scopes: &[crate::scope::RenderScope],
) -> Vec<(String, String)> {
    let mut routes = Vec::new();
    for file in source.list_files() {
        let source = Path::new(&file);
        let matches = scopes.iter().filter_map(|scope| {
            source
                .strip_prefix(&scope.source_dir)
                .ok()
                .map(|local| (scope, local))
        });
        let mut matched = false;
        for (scope, local) in matches {
            matched = true;
            let local = local.to_string_lossy().replace('\\', "/");
            if crate::util::is_public_static_asset(&local) {
                let route = crate::prefix_route(&scope.prefix, &format!("/{local}"));
                routes.push((file.clone(), route.trim_start_matches('/').to_string()));
            }
        }
        if !matched && crate::util::is_public_static_asset(&file) {
            routes.push((file.clone(), file));
        }
    }
    routes
}

impl crate::BuiltSite {
    pub(crate) fn validate(self) -> anyhow::Result<Self> {
        let mut owners = std::collections::HashMap::new();
        for (route, owner) in self
            .pages
            .iter()
            .map(|p| (&p.route.route_path, &p.route.relative_path))
            .chain(self.list_pages.iter().map(|p| (&p.route_path, &p.title)))
            .chain(self.terms_pages.iter().map(|p| (&p.route_path, &p.title)))
        {
            let output = crate::route_to_file_path(Path::new(""), route)?;
            if let Some(previous) = owners.insert(output.clone(), owner) {
                anyhow::bail!(
                    "Conflicting output {} for '{}' and '{}'",
                    output.display(),
                    previous,
                    owner
                );
            }
        }
        for (file, route) in &self.static_assets {
            if let Some(owner) = owners.insert(Path::new(route).to_path_buf(), file) {
                anyhow::bail!("Conflicting output {route} for '{owner}' and static asset '{file}'");
            }
        }
        if self.config.markdown.check_dead_links {
            let missing = self.dead_links();
            if !missing.is_empty() {
                anyhow::bail!(
                    "Found {} dead link(s): {}",
                    missing.len(),
                    missing.join("; ")
                );
            }
        }
        Ok(self)
    }

    /// Find broken internal content and navigation links against the final,
    /// published routes, including generated collections, taxonomies and assets.
    pub fn dead_links(&self) -> Vec<String> {
        use std::collections::{BTreeSet, HashSet};
        let mut routes: HashSet<String> = self
            .pages
            .iter()
            .map(|p| p.route.route_path.as_str())
            .chain(self.generated_route_paths())
            .map(|route| route.trim_end_matches('/').to_string())
            .collect();
        if self.has_redirects {
            routes.extend(
                self.config
                    .redirects
                    .keys()
                    .chain(self.pages.iter().flat_map(|p| &p.frontmatter.aliases))
                    .map(|alias| alias.trim_end_matches('/').to_string()),
            );
        }
        let assets: HashSet<String> = self
            .static_assets
            .iter()
            .map(|(_, path)| format!("/{path}"))
            .collect();
        let base = crate::util::join_base_path(&self.config.base, "/");
        let base = base.trim_end_matches('/');
        let mut missing = BTreeSet::new();
        let mut check = |reference: &str, owner: &str| {
            if !reference.starts_with('/') || reference.starts_with("//") {
                return;
            }
            let path = reference.split(['?', '#']).next().unwrap_or(reference);
            let decoded = percent_encoding::percent_decode_str(path).decode_utf8_lossy();
            let path = decoded.as_ref();
            let local = path
                .strip_prefix(base)
                .filter(|rest| rest.is_empty() || rest.starts_with('/'))
                .unwrap_or(path);
            if local.is_empty()
                || local == "/"
                || routes.contains(local.trim_end_matches('/'))
                || assets.contains(local)
            {
                return;
            }
            missing.insert(format!("{owner} -> {reference}"));
        };
        for page in &self.pages {
            let owner = &page.route.route_path;
            for link in crate::markdown::collect_internal_links(&page.content_html) {
                check(&link, owner);
            }
            if let Some(hero) = &page.frontmatter.hero {
                for action in hero.actions.iter().flatten() {
                    check(&action.url, owner);
                }
            }
            for feature in page.frontmatter.features.iter().flatten() {
                if let Some(link) = &feature.url {
                    check(link, owner);
                }
            }
        }
        if self.scopes.is_empty() {
            for item in &self.nav {
                check(&item.url, "navigation");
            }
        }
        for scope in &self.scopes {
            let owner = format!("navigation {}", scope.prefix);
            for item in &scope.nav {
                check(&item.url, &owner);
            }
        }
        fn visit(items: &[novel_shared::SidebarItem], check: &mut impl FnMut(&str)) {
            for item in items {
                match item {
                    novel_shared::SidebarItem::Link { url, .. } => check(url),
                    novel_shared::SidebarItem::Group { items, .. } => visit(items, check),
                    novel_shared::SidebarItem::Divider => {}
                }
            }
        }
        for (section, items) in &self.sidebar {
            visit(items, &mut |url| check(url, section));
        }
        missing.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_file_path_to_route() {
        assert_eq!(file_path_to_route(Path::new("index.md")), "/");
        assert_eq!(file_path_to_route(Path::new("guide/index.md")), "/guide/");
        assert_eq!(
            file_path_to_route(Path::new("guide/intro.md")),
            "/guide/intro"
        );
        assert_eq!(
            file_path_to_route(Path::new("guide/getting-started.md")),
            "/guide/getting-started"
        );
    }

    #[test]
    fn test_typst_file_path_to_route() {
        assert_eq!(file_path_to_route(Path::new("index.typ")), "/");
        assert_eq!(file_path_to_route(Path::new("guide/index.typ")), "/guide/");
        assert_eq!(
            file_path_to_route(Path::new("guide/intro.typ")),
            "/guide/intro"
        );
    }

    #[test]
    fn test_is_content_file() {
        assert!(is_content_file("index.md"));
        assert!(is_content_file("guide/intro.typ"));
        assert!(!is_content_file("image.png"));
        assert!(!is_content_file("style.css"));
    }
}
