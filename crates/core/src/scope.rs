use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::config::{LocaleConfig, SiteConfig, VersionConfig, VersioningConfig};
use crate::model::navigation::{NavItem, SidebarItem, VersionLink};
use crate::model::page::PageData;
use crate::{builder, util};

pub(crate) struct BuildScope<'a> {
    pub root: PathBuf,
    pub prefix: String,
    pub version: Option<&'a VersionConfig>,
    pub locale: Option<&'a LocaleConfig>,
    pub config: SiteConfig,
    pub default: bool,
}

pub(crate) struct RenderScope {
    pub prefix: String,
    pub source_dir: PathBuf,
    pub config: SiteConfig,
    pub nav: Vec<NavItem>,
}

pub(crate) fn build_scopes(site: &SiteConfig) -> anyhow::Result<Vec<BuildScope<'_>>> {
    let root = Path::new("");
    let mut versions = vec![(None, root.to_path_buf(), String::new(), true)];
    if let Some(settings) = &site.versions {
        anyhow::ensure!(
            settings
                .items
                .iter()
                .any(|v| is_current_version(settings, &v.code)),
            "Current documentation version {:?} is not configured",
            settings.current
        );
        let mut codes = HashSet::new();
        versions.clear();
        for version in &settings.items {
            validate_code("version", &version.code, &mut codes)?;
            let path = version_route_prefix(settings, version);
            anyhow::ensure!(
                !path.contains(['?', '#', '\\'])
                    && !path.split('/').any(|c| matches!(c, "." | ".."))
                    && !path.contains("//"),
                "Invalid documentation version prefix: {path}"
            );
            versions.push((
                Some(version),
                crate::util::safe_join_relative(root, version_dir(version))?,
                path,
                is_current_version(settings, &version.code),
            ));
        }
    }
    if let Some(i18n) = &site.i18n {
        anyhow::ensure!(
            i18n.locales.iter().any(|l| l.code == i18n.default_locale),
            "Default locale {:?} is not configured",
            i18n.default_locale
        );
        let mut codes = HashSet::new();
        for locale in &i18n.locales {
            validate_code("locale", &locale.code, &mut codes)?;
            anyhow::ensure!(
                !locale.dir.trim().is_empty(),
                "Missing directory for locale {}",
                locale.code
            );
        }
    }
    let mut scopes = Vec::new();
    for (version, root, prefix, current) in versions {
        if let Some(i18n) = &site.i18n {
            for locale in &i18n.locales {
                scopes.push(BuildScope {
                    root: crate::util::safe_join_relative(&root, &locale.dir)?,
                    prefix: combine_route_prefixes(&prefix, &normalize_route_prefix(&locale.code)),
                    config: config_for_locale(site, locale),
                    version,
                    locale: Some(locale),
                    default: current && locale.code == i18n.default_locale,
                });
            }
        } else {
            scopes.push(BuildScope {
                root,
                prefix,
                config: site.clone(),
                version,
                locale: None,
                default: current,
            });
        }
    }
    let mut prefixes = HashSet::new();
    for scope in &scopes {
        anyhow::ensure!(
            prefixes.insert(&scope.prefix),
            "Duplicate documentation route prefix: {:?}",
            scope.prefix
        );
    }
    Ok(scopes)
}

fn validate_code(kind: &str, code: &str, codes: &mut HashSet<String>) -> anyhow::Result<()> {
    anyhow::ensure!(
        !code.is_empty()
            && !matches!(code, "." | "..")
            && !code.contains(['/', '\\', '?', '#'])
            && !code.contains(char::is_whitespace),
        "Invalid {kind} code: {code:?}"
    );
    anyhow::ensure!(
        codes.insert(code.to_ascii_lowercase()),
        "Duplicate {kind} code: {code}"
    );
    Ok(())
}

pub(crate) fn rewrite_base_links_in_html(html: &str, base: &str) -> String {
    let normalized_base = util::join_base_path(base, "/");
    let base_prefix = normalized_base.trim_end_matches('/');
    if base_prefix.is_empty() || base_prefix == "/" {
        return html.to_string();
    }

    use std::sync::LazyLock;
    static HREF_OR_SRC_RE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#"(href|src)="(/[^"]*)""#).expect("valid regex"));
    HREF_OR_SRC_RE
        .replace_all(html, |caps: &regex::Captures| {
            let attr = caps.get(1).expect("group 1").as_str();
            let path = caps.get(2).expect("group 2").as_str();
            let new_path = if path == base_prefix || path.starts_with(&format!("{base_prefix}/")) {
                path.to_string()
            } else {
                util::join_base_path(base, path)
            };
            format!(r#"{}="{}""#, attr, new_path)
        })
        .into_owned()
}

fn version_dir(version: &VersionConfig) -> String {
    if version.dir.trim().is_empty() {
        version.code.clone()
    } else {
        version.dir.clone()
    }
}

fn version_label(version: &VersionConfig) -> String {
    if version.label.trim().is_empty() {
        version.code.clone()
    } else {
        version.label.clone()
    }
}

pub(crate) fn is_current_version(versions: &VersioningConfig, code: &str) -> bool {
    if versions.current.trim().is_empty() {
        versions
            .items
            .first()
            .map(|v| v.code == code)
            .unwrap_or(false)
    } else {
        versions.current == code
    }
}

pub(crate) fn version_route_prefix(versions: &VersioningConfig, version: &VersionConfig) -> String {
    if let Some(ref path) = version.path {
        return normalize_route_prefix(path);
    }
    if is_current_version(versions, &version.code) {
        String::new()
    } else {
        normalize_route_prefix(&format!("/{}", version.code.trim_matches('/')))
    }
}

pub(crate) fn matches_route_prefix(route: &str, prefix: &str) -> bool {
    route
        .strip_prefix(prefix)
        .is_some_and(|tail| tail.is_empty() || prefix.ends_with('/') || tail.starts_with('/'))
}

fn normalize_route_prefix(prefix: &str) -> String {
    let trimmed = prefix.trim().trim_matches('/');
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("/{}", trimmed)
    }
}

fn combine_route_prefixes(left: &str, right: &str) -> String {
    match (left.is_empty(), right.is_empty()) {
        (true, true) => String::new(),
        (true, false) => right.to_string(),
        (false, true) => left.to_string(),
        (false, false) => format!("{}{}", left.trim_end_matches('/'), right),
    }
}

fn config_for_locale(config: &SiteConfig, locale: &LocaleConfig) -> SiteConfig {
    let mut locale_config = config.clone();
    locale_config.lang = locale.code.clone();

    if let Some(ref title) = locale.title {
        locale_config.title = title.clone();
    }
    if let Some(ref desc) = locale.description {
        locale_config.description = desc.clone();
    }
    if let Some(ref theme_overrides) = locale.theme {
        if let Some(ref nav) = theme_overrides.nav {
            locale_config.theme.nav = nav.clone();
        }
        if let Some(ref sidebar) = theme_overrides.sidebar {
            locale_config.theme.sidebar = sidebar.clone();
        }
        if let Some(ref footer) = theme_overrides.footer {
            locale_config.theme.footer = Some(footer.clone());
        }
        if let Some(ref text) = theme_overrides.edit_text {
            locale_config.theme.edit_text = Some(text.clone());
        }
        if let Some(ref text) = theme_overrides.git_updated_text {
            locale_config.theme.git_updated_text = Some(text.clone());
        }
    }

    locale_config
}

pub(crate) fn prefix_route(prefix: &str, route: &str) -> String {
    if prefix.is_empty() {
        return route.to_string();
    }
    if route == "/" {
        format!("{}/", prefix)
    } else {
        format!("{}{}", prefix, route)
    }
}

fn prefix_nav_items(nav: Vec<NavItem>, prefix: &str, known_prefixes: &[String]) -> Vec<NavItem> {
    nav.into_iter()
        .map(|mut item| {
            item.url = prefix_version_path(&item.url, prefix, known_prefixes);
            if let Some(ref mut active_match) = item.active_match {
                *active_match = prefix_version_path(active_match, prefix, known_prefixes);
            }
            item
        })
        .collect()
}

fn prefix_sidebar_map(
    sidebar: HashMap<String, Vec<SidebarItem>>,
    prefix: &str,
    known_prefixes: &[String],
) -> HashMap<String, Vec<SidebarItem>> {
    if prefix.is_empty() {
        return sidebar;
    }
    sidebar
        .into_iter()
        .map(|(key, items)| {
            (
                prefix_version_path(&key, prefix, known_prefixes),
                prefix_sidebar_items(items, prefix, known_prefixes),
            )
        })
        .collect()
}

fn prefix_sidebar_items(
    items: Vec<SidebarItem>,
    prefix: &str,
    known_prefixes: &[String],
) -> Vec<SidebarItem> {
    items
        .into_iter()
        .map(|item| match item {
            SidebarItem::Link { text, url } => SidebarItem::Link {
                text,
                url: prefix_version_path(&url, prefix, known_prefixes),
            },
            SidebarItem::Group {
                text,
                collapsed,
                items,
            } => SidebarItem::Group {
                text,
                collapsed,
                items: prefix_sidebar_items(items, prefix, known_prefixes),
            },
            SidebarItem::Divider => SidebarItem::Divider,
        })
        .collect()
}

pub(crate) fn apply_scope(
    result: &mut builder::BuildResult,
    scope: &BuildScope<'_>,
    known_prefixes: &[String],
) {
    let prefix = &scope.prefix;
    result.nav = prefix_nav_items(
        std::mem::take(&mut result.nav),
        prefix,
        if scope.config.theme.nav.is_empty() {
            &[]
        } else {
            known_prefixes
        },
    );
    result.sidebar = prefix_sidebar_map(
        std::mem::take(&mut result.sidebar),
        prefix,
        if scope.config.theme.sidebar.is_empty() {
            &[]
        } else {
            known_prefixes
        },
    );
    for page in &mut result.pages {
        page.route.version = scope.version.map(|v| v.code.clone());
        page.route.locale = scope.locale.map(|l| l.code.clone());
        if let Some(collection) = &mut page.collection {
            *collection = prefix_route(prefix, &format!("/{collection}"))
                .trim_start_matches('/')
                .to_string();
        }
        page.route.route_path = prefix_route(prefix, &page.route.route_path);

        if let Some(ref mut prev) = page.prev_page {
            prev.url = prefix_route(prefix, &prev.url);
        }
        if let Some(ref mut next) = page.next_page {
            next.url = prefix_route(prefix, &next.url);
        }
        for crumb in &mut page.breadcrumbs {
            crumb.url = prefix_route(prefix, &crumb.url);
        }

        if !prefix.is_empty() {
            if let Some(target) = &mut page.frontmatter.redirect {
                *target = prefix_version_path(target, prefix, known_prefixes);
            }
            for alias in &mut page.frontmatter.aliases {
                *alias = prefix_version_path(alias, prefix, known_prefixes);
            }
            page.content_html =
                rewrite_version_links_in_html(&page.content_html, prefix, known_prefixes);
            if let Some(ref mut summary) = page.summary_html {
                *summary = rewrite_version_links_in_html(summary, prefix, known_prefixes);
            }
            if let Some(ref mut hero) = page.frontmatter.hero
                && let Some(ref mut actions) = hero.actions
            {
                for action in actions {
                    action.url = prefix_version_path(&action.url, prefix, known_prefixes);
                }
            }
            if let Some(ref mut features) = page.frontmatter.features {
                for feature in features {
                    if let Some(ref mut url) = feature.url {
                        *url = prefix_version_path(url, prefix, known_prefixes);
                    }
                }
            }
        }
    }
    for list in &mut result.list_pages {
        let paginator = &mut list.paginator;
        list.route_path = prefix_route(prefix, &list.route_path);
        paginator.route_path.clone_from(&list.route_path);
        paginator.base_route = prefix_route(prefix, &paginator.base_route);
        for url in [&mut paginator.prev_url, &mut paginator.next_url]
            .into_iter()
            .flatten()
        {
            *url = prefix_route(prefix, url);
        }
        for item in &mut paginator.items {
            item.url = prefix_route(prefix, &item.url);
            if let Some(summary) = &mut item.summary_html {
                *summary = rewrite_version_links_in_html(summary, prefix, known_prefixes);
            }
        }
    }
    for terms in &mut result.terms_pages {
        terms.route_path = prefix_route(prefix, &terms.route_path);
        for term in &mut terms.terms {
            term.url = prefix_route(prefix, &term.url);
        }
    }
}

fn rewrite_version_links_in_html(html: &str, prefix: &str, known_prefixes: &[String]) -> String {
    use std::sync::LazyLock;
    static HREF_OR_SRC_RE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#"(href|src)="(/[^"]*)""#).expect("valid regex"));
    HREF_OR_SRC_RE
        .replace_all(html, |caps: &regex::Captures| {
            let attr = caps.get(1).expect("group 1").as_str();
            let path = caps.get(2).expect("group 2").as_str();
            let new_path = prefix_version_path(path, prefix, known_prefixes);
            format!(r#"{}="{}""#, attr, new_path)
        })
        .into_owned()
}

fn prefix_version_path(path: &str, prefix: &str, known_prefixes: &[String]) -> String {
    if prefix.is_empty()
        || path.is_empty()
        || path.starts_with("http://")
        || path.starts_with("https://")
        || path.starts_with("//")
        || path.starts_with("mailto:")
        || path.starts_with("tel:")
        || path.starts_with('#')
        || path.starts_with('?')
    {
        return path.to_string();
    }
    if !path.starts_with('/') {
        return path.to_string();
    }
    for known in known_prefixes {
        let exact = known.as_str();
        let nested = format!("{}/", known.trim_end_matches('/'));
        if path.split(['?', '#']).next() == Some(exact) || path.starts_with(&nested) {
            return path.to_string();
        }
    }
    prefix_route(prefix, path)
}

/// Build a `relative_path -> [(locale, route_path), ...]` map from all
/// pages, then copy the matching list onto each page's `translations`
/// field. Pages without a `locale` (single-locale build) or whose
/// `relative_path` is empty (virtual pages like taxonomy / archive indices)
/// are skipped.
pub(crate) fn populate_translations(pages: &mut [PageData]) {
    use std::collections::BTreeMap;
    let mut groups: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for page in pages.iter() {
        let Some(locale) = page.route.locale.as_deref() else {
            continue;
        };
        if page.route.relative_path.is_empty() {
            continue;
        }
        let key = format!(
            "{}\0{}",
            page.route.version.as_deref().unwrap_or(""),
            page.route.relative_path
        );
        groups
            .entry(key)
            .or_default()
            .push((locale.to_string(), page.route.route_path.clone()));
    }
    // Sort each group by locale for stable output.
    for list in groups.values_mut() {
        list.sort_by(|a, b| a.0.cmp(&b.0));
    }
    for page in pages.iter_mut() {
        if page.route.relative_path.is_empty() {
            continue;
        }
        let key = format!(
            "{}\0{}",
            page.route.version.as_deref().unwrap_or(""),
            page.route.relative_path
        );
        if let Some(list) = groups.get(&key) {
            // Only emit if there is actually more than one version.
            if list.len() > 1 {
                page.translations = list.clone();
            }
        }
    }
}

/// Populate links to the same relative path across configured doc versions.
pub(crate) fn populate_version_links(pages: &mut [PageData], versions: Option<&VersioningConfig>) {
    use std::collections::BTreeMap;

    let Some(versions) = versions else {
        return;
    };
    if versions.items.is_empty() {
        return;
    }

    let labels: HashMap<String, String> = versions
        .items
        .iter()
        .map(|v| (v.code.clone(), version_label(v)))
        .collect();
    let order: HashMap<String, usize> = versions
        .items
        .iter()
        .enumerate()
        .map(|(idx, v)| (v.code.clone(), idx))
        .collect();

    let mut groups: BTreeMap<String, Vec<VersionLink>> = BTreeMap::new();
    for page in pages.iter() {
        let Some(code) = page.route.version.as_deref() else {
            continue;
        };
        if page.route.relative_path.is_empty() {
            continue;
        }
        let key = format!(
            "{}\0{}",
            page.route.locale.as_deref().unwrap_or(""),
            page.route.relative_path
        );
        groups.entry(key).or_default().push(VersionLink {
            code: code.to_string(),
            label: labels
                .get(code)
                .cloned()
                .unwrap_or_else(|| code.to_string()),
            url: page.route.route_path.clone(),
            current: false,
        });
    }

    for links in groups.values_mut() {
        links.sort_by_key(|link| order.get(&link.code).copied().unwrap_or(usize::MAX));
    }

    for page in pages.iter_mut() {
        let Some(current_code) = page.route.version.as_deref() else {
            continue;
        };
        let key = format!(
            "{}\0{}",
            page.route.locale.as_deref().unwrap_or(""),
            page.route.relative_path
        );
        let Some(links) = groups.get(&key) else {
            continue;
        };
        if links.len() <= 1 {
            continue;
        }
        page.version_links = links
            .iter()
            .cloned()
            .map(|mut link| {
                link.current = link.code == current_code;
                link
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::{prefix_version_path, rewrite_base_links_in_html, version_route_prefix};
    use crate::util::is_public_static_asset;

    #[test]
    fn rewrite_base_links_prefixes_without_doubling() {
        let input = r#"<a href="/guide/x">a</a> <img src="/docs/logo.png">"#;
        let out = rewrite_base_links_in_html(input, "/docs/");
        assert_eq!(
            out,
            r#"<a href="/docs/guide/x">a</a> <img src="/docs/logo.png">"#
        );
    }

    #[test]
    fn version_prefix_defaults_current_to_unprefixed() {
        let versions = crate::config::VersioningConfig {
            current: "v2".to_string(),
            items: vec![
                crate::config::VersionConfig {
                    code: "v2".to_string(),
                    label: "2.0".to_string(),
                    dir: "v2".to_string(),
                    path: None,
                },
                crate::config::VersionConfig {
                    code: "v1".to_string(),
                    label: "1.0".to_string(),
                    dir: "v1".to_string(),
                    path: None,
                },
            ],
        };

        assert_eq!(version_route_prefix(&versions, &versions.items[0]), "");
        assert_eq!(version_route_prefix(&versions, &versions.items[1]), "/v1");
    }

    #[test]
    fn version_link_rewriter_prefixes_bare_internal_paths() {
        let known = vec!["/v1".to_string(), "/v2".to_string()];

        assert_eq!(
            prefix_version_path("/guide/intro", "/v1", &known),
            "/v1/guide/intro"
        );
        assert_eq!(
            prefix_version_path("/v2/guide/intro", "/v1", &known),
            "/v2/guide/intro"
        );
        assert_eq!(
            prefix_version_path("https://example.com", "/v1", &known),
            "https://example.com"
        );
    }

    #[test]
    fn static_asset_filter_skips_internal_control_files() {
        assert!(!is_public_static_asset("guide/intro.md"));
        assert!(!is_public_static_asset("data/authors.toml"));
        assert!(!is_public_static_asset("posts/_collection.toml"));
        assert!(!is_public_static_asset("guide/_meta.json"));
        assert!(is_public_static_asset("images/logo.png"));
        assert!(is_public_static_asset("_headers"));
    }
}
