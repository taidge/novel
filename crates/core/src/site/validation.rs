use std::path::Path;

impl super::BuiltSite {
    pub(super) fn validate(self) -> anyhow::Result<Self> {
        let mut owners = std::collections::HashMap::new();
        for (route, owner) in self
            .pages
            .iter()
            .map(|p| {
                let owner = if p.route.relative_path.is_empty() {
                    &p.title
                } else {
                    &p.route.relative_path
                };
                (&p.route.route_path, owner)
            })
            .chain(self.list_pages.iter().map(|p| (&p.route_path, &p.title)))
            .chain(self.terms_pages.iter().map(|p| (&p.route_path, &p.title)))
        {
            let output = crate::builder::route_to_file_path(Path::new(""), route)?;
            if let Some(previous) = owners.insert(output.clone(), owner) {
                anyhow::bail!(
                    "Conflicting output {} for '{}' and '{}'",
                    output.display(),
                    previous,
                    owner
                );
            }
        }
        for crate::assets::StaticAsset {
            file_path: file,
            route,
            ..
        } in &self.static_assets
        {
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
            .map(|asset| format!("/{}", asset.route))
            .collect();
        let base = crate::util::join_base_path(&self.config.base, "/");
        let base = base.trim_end_matches('/');
        let mut missing = BTreeSet::new();
        // Render only pages targeted by a fragment, once per validation pass.
        // The surrounding layout can supply targets absent from the Markdown.
        let mut anchors: std::collections::HashMap<_, _> = self
            .pages
            .iter()
            .map(|page| {
                let content_ids = ID
                    .captures_iter(&page.content_html)
                    .map(|caps| caps.get(1).unwrap().as_str())
                    .collect::<HashSet<_>>();
                (
                    page.route.route_path.trim_end_matches('/'),
                    (page, content_ids, None),
                )
            })
            .collect();
        static ID: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r#"(?i)\sid\s*=\s*["']?([^\s"'<>]+)"#).unwrap()
        });
        let mut check = |reference: &str, owner: &str| {
            if (!reference.starts_with('/') && !reference.starts_with('#'))
                || reference.starts_with("//")
            {
                return;
            }
            let path = reference.split(['?', '#']).next().unwrap_or(reference);
            let path = if path.is_empty() { owner } else { path };
            let decoded = percent_encoding::percent_decode_str(path).decode_utf8_lossy();
            let path = decoded.as_ref();
            let local = if reference.starts_with('#') {
                path
            } else {
                path.strip_prefix(base)
                    .filter(|rest| rest.is_empty() || rest.starts_with('/'))
                    .unwrap_or(path)
            };
            if let Some((_, fragment)) = reference.split_once('#')
                && !fragment.is_empty()
                && let Some((page, content_ids, cached)) =
                    anchors.get_mut(local.trim_end_matches('/'))
            {
                let decoded = percent_encoding::percent_decode_str(fragment).decode_utf8_lossy();
                if content_ids.contains(decoded.as_ref()) {
                    return;
                }
                let ids = cached.get_or_insert_with(|| {
                    let html = self.render_page(page);
                    ID.captures_iter(html.as_deref().unwrap_or(&page.content_html))
                        .map(|caps| caps[1].to_owned())
                        .collect::<HashSet<_>>()
                });
                if !ids.contains(decoded.as_ref()) {
                    missing.insert(format!("{owner} -> {reference}"));
                }
                return;
            }
            if ((local.is_empty() || local == "/") && self.config.i18n.is_some())
                || routes.contains(local.trim_end_matches('/'))
                || assets.contains(local)
            {
                return;
            }
            missing.insert(format!("{owner} -> {reference}"));
        };
        for page in &self.pages {
            let owner = &page.route.route_path;
            static FRAGMENT: std::sync::LazyLock<regex::Regex> =
                std::sync::LazyLock::new(|| regex::Regex::new(r##"\shref="(#[^"]+)""##).unwrap());
            for caps in FRAGMENT.captures_iter(&page.content_html) {
                check(&caps[1], owner);
            }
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
                if !item.url.starts_with('#') {
                    check(&item.url, "navigation");
                }
            }
        }
        for scope in &self.scopes {
            let owner = format!("navigation {}", scope.prefix);
            for item in &scope.nav {
                if !item.url.starts_with('#') {
                    check(&item.url, &owner);
                }
            }
        }
        fn visit(items: &[crate::model::navigation::SidebarItem], check: &mut impl FnMut(&str)) {
            for item in items {
                match item {
                    crate::model::navigation::SidebarItem::Link { url, .. } => check(url),
                    crate::model::navigation::SidebarItem::Group { items, .. } => {
                        visit(items, check)
                    }
                    crate::model::navigation::SidebarItem::Divider => {}
                }
            }
        }
        for (section, items) in &self.sidebar {
            visit(items, &mut |url| {
                if !url.starts_with('#') {
                    check(url, section);
                }
            });
        }
        missing.into_iter().collect()
    }
}
