use std::collections::HashSet;
use std::path::Path;

use anyhow::Result;
use novel_core::Novel;
use tracing::{info, warn};

pub fn run_check(project_root: &Path) -> Result<()> {
    info!("Checking site...");

    let mut builder = crate::load_cli_site(project_root)?;
    // Collect broken links alongside all other check diagnostics, even when
    // a production build would stop immediately on the first category.
    builder.config_mut().markdown.check_dead_links = false;
    let site = builder.build()?;
    let missing = site.dead_links();
    let mut errors = missing.len();
    for reference in missing {
        warn!("Dead link: {reference}");
    }
    for page in site.pages() {
        if page.description.is_empty() {
            warn!(
                "Missing description: {} ({})",
                page.route.route_path, page.route.relative_path
            );
            errors += 1;
        }
    }

    // Sidebar membership is distinct from graph reachability.
    let mut sidebar_links = HashSet::new();
    for items in site.sidebar().values() {
        collect_sidebar_links(items, &mut sidebar_links);
    }

    for page in site.pages() {
        if matches!(
            page.frontmatter.layout.as_deref(),
            Some("home") | Some("404")
        ) {
            continue;
        }
        if page.route.route_path.ends_with('/') {
            continue;
        }
        if !sidebar_links.contains(page.route.route_path.as_str()) {
            warn!(
                "Page missing from sidebar: {} ({})",
                page.route.route_path, page.route.relative_path
            );
            errors += 1;
        }
    }

    if let Err(error) = novel_core::project::output_dir(site.config(), project_root) {
        warn!("Invalid output directory: {error:#}");
        errors += 1;
    }
    if let Err(error) = site.check_output() {
        warn!("Cannot generate site: {error:#}");
        errors += 1;
    }

    if errors > 0 {
        anyhow::bail!("{} issue(s) found", errors);
    }

    info!("All checks passed!");
    Ok(())
}

fn collect_sidebar_links<'a>(
    items: &'a [novel_core::model::navigation::SidebarItem],
    links: &mut HashSet<&'a str>,
) {
    for item in items {
        match item {
            novel_core::model::navigation::SidebarItem::Link { url, .. } => {
                links.insert(url.as_str());
            }
            novel_core::model::navigation::SidebarItem::Group { items, .. } => {
                collect_sidebar_links(items, links);
            }
            novel_core::model::navigation::SidebarItem::Divider => {}
        }
    }
}
