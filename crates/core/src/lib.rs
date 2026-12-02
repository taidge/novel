// Public extension surface — things external crates reasonably want to
// import to build plugins, custom templates, or serve pages.
pub mod assets;
pub mod data;
pub mod error;
pub mod markdown;
pub mod plugin;
pub mod plugins;
#[cfg(feature = "salvo")]
pub mod serve;
pub mod template;

// Internal implementation details — the public API is [`Novel`], [`DirNovel`],
// [`EmbedNovel`], [`BuiltSite`] and anything re-exported from the modules
// above. Downstream crates should not reach into these modules directly.
pub(crate) mod build_summary;
pub(crate) mod builder;
pub(crate) mod content;
pub(crate) mod dates;
pub(crate) mod frontmatter;
pub(crate) mod fs_retry;
mod git_dates;
pub(crate) mod pagination;
pub(crate) mod post_process;
pub(crate) mod routing;
pub(crate) mod scope;
pub(crate) mod search;
pub(crate) mod sidebar;
pub(crate) mod source;
pub(crate) mod taxonomy;
pub(crate) mod typst_processor;
pub(crate) mod util;

use anyhow::Result;
use novel_shared::config::{LocaleConfig, SiteConfig, VersionConfig, VersioningConfig};
use novel_shared::{NavItem, PageData, SidebarItem, VersionLink};
use plugin::{BuiltSiteView, Plugin, PluginRegistry};
use rust_embed::Embed;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use tracing::info;

use builder::{build_pages, route_to_file_path};
use post_process::{ListPage, TermsPage};
use scope::RenderScope;
use search::generate_search_index;
use source::{DirSource, DocsSource, EmbedSource};
use template::TemplateEngine;

/// Clean the configured output, coordinating with any concurrent publication.
pub fn clean_output(config: &SiteConfig, project_root: &Path) -> Result<()> {
    let output = config.output_dir_checked(project_root)?;
    fs_retry::clean(&output)
}

/// Static asset contents
pub const CSS_CONTENT: &str = include_str!("../assets/style.css");
pub const JS_CONTENT: &str = include_str!("../assets/main.js");

// ---------------------------------------------------------------------------
// Novel -- trait
// ---------------------------------------------------------------------------

/// Common interface for Novel documentation site builders.
///
/// Both [`DirNovel`] (filesystem-backed) and [`EmbedNovel`] (rust-embed-backed)
/// implement this trait.
pub trait Novel {
    /// Access the current site configuration.
    fn current_config(&self) -> &SiteConfig;

    /// Build the site: parse all markdown, generate navigation, and prepare
    /// everything needed to render pages.
    fn build(&mut self) -> Result<BuiltSite>;
}

// ---------------------------------------------------------------------------
// DirNovel -- filesystem-backed builder
// ---------------------------------------------------------------------------

/// Builder for constructing a documentation site from a filesystem directory.
///
/// # Usage
///
/// **Standalone (with `novel.toml`)**
/// ```no_run
/// use novel_core::{Novel, DirNovel};
/// let site = DirNovel::load(".")?.build()?;
/// site.write_to("dist")?;
/// # Ok::<(), anyhow::Error>(())
/// ```
///
/// **As a library**
/// ```no_run
/// use novel_core::{Novel, DirNovel};
/// let site = DirNovel::new("docs")
///     .title("My API Docs")
///     .build()?;
///
/// if let Some(page) = site.page("/guide/intro") {
///     let html = site.render_page(page)?;
/// }
/// # Ok::<(), anyhow::Error>(())
/// ```
pub struct DirNovel {
    config: SiteConfig,
    project_root: PathBuf,
    plugins: PluginRegistry,
}

impl DirNovel {
    /// Create from a docs directory with default config.
    ///
    /// `docs_dir` is the directory containing `.md` files.
    /// The project root is set to its parent (or `.` if it has none).
    pub fn new(docs_dir: impl AsRef<Path>) -> Self {
        let docs_dir = docs_dir.as_ref();
        let project_root = docs_dir.parent().unwrap_or(Path::new(".")).to_path_buf();
        let root_rel = docs_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "docs".to_string());

        let config = SiteConfig {
            docs_dir: root_rel,
            ..SiteConfig::default()
        };
        Self {
            config,
            project_root,
            plugins: PluginRegistry::default(),
        }
    }

    /// Load from a project root that contains `novel.toml`.
    pub fn load(project_root: impl AsRef<Path>) -> Result<Self> {
        let project_root = project_root.as_ref().to_path_buf();
        let config = SiteConfig::load(&project_root)?;
        Ok(Self {
            config,
            project_root,
            plugins: PluginRegistry::default(),
        })
    }

    // -- builder setters ----------------------------------------------------

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.config.title = title.into();
        self
    }

    pub fn description(mut self, desc: impl Into<String>) -> Self {
        self.config.description = desc.into();
        self
    }

    pub fn base(mut self, base: impl Into<String>) -> Self {
        self.config.base = base.into();
        self
    }

    pub fn lang(mut self, lang: impl Into<String>) -> Self {
        self.config.lang = lang.into();
        self
    }

    pub fn output_dir(mut self, dir: impl Into<String>) -> Self {
        self.config.output_dir = dir.into();
        self
    }

    pub fn site_url(mut self, url: impl Into<String>) -> Self {
        self.config.site_url = Some(url.into());
        self
    }

    /// Replace the entire theme config.
    pub fn theme(mut self, theme: novel_shared::config::ThemeConfig) -> Self {
        self.config.theme = theme;
        self
    }

    /// Mutate the theme config in place via a closure.
    pub fn with_theme(mut self, f: impl FnOnce(&mut novel_shared::config::ThemeConfig)) -> Self {
        f(&mut self.config.theme);
        self
    }

    /// Replace the entire site config.
    pub fn config(mut self, config: SiteConfig) -> Self {
        self.config = config;
        self
    }

    /// Mutable access to the site config (for in-place tweaks before build).
    pub fn config_mut(&mut self) -> &mut SiteConfig {
        &mut self.config
    }

    /// Override the project root (affects file-embed resolution etc.).
    pub fn project_root(mut self, root: impl AsRef<Path>) -> Self {
        self.project_root = root.as_ref().to_path_buf();
        self
    }

    /// Register a plugin.
    pub fn plugin(self, p: impl Plugin + 'static) -> Self {
        self.plugins.lock().items.push(Box::new(p));
        self
    }
}

impl Novel for DirNovel {
    fn current_config(&self) -> &SiteConfig {
        &self.config
    }

    fn build(&mut self) -> Result<BuiltSite> {
        let mut config = self.config.clone();
        let mut registry = self.plugins.lock();
        registry.prepare_build(&mut config);
        let active_plugins = &registry.items;

        let docs_root = config.docs_root_checked(&self.project_root)?;
        if !docs_root.exists() {
            anyhow::bail!(
                "Docs root directory does not exist: {}",
                docs_root.display()
            );
        }

        let git_dates = git_dates::GitDates::load(&docs_root, config.theme.show_git_updated_at);
        let mut all_pages = Vec::new();
        let mut merged_nav = Vec::new();
        let mut merged_sidebar = HashMap::new();

        let scopes = scope::build_scopes(&config, &docs_root)?;
        let known_prefixes: Vec<String> = scopes
            .iter()
            .map(|s| s.prefix.clone())
            .filter(|p| !p.is_empty())
            .collect();
        let mut render_scopes = Vec::new();
        let mut list_pages = Vec::new();
        let mut terms_pages = Vec::new();
        for scope in scopes {
            if !scope.root.is_dir() {
                tracing::warn!("Docs directory does not exist: {}", scope.root.display());
                continue;
            }
            let source = DirSource::new(scope.root.clone());
            let mut br = build_pages(
                &source,
                &scope.config,
                Some(&self.project_root),
                Some(&scope.root),
                active_plugins,
            )?;
            git_dates.apply(&scope.root, &mut br.pages);
            apply_scope(&mut br, &scope, &known_prefixes);
            if scope.default || render_scopes.is_empty() {
                merged_nav = br.nav.clone();
            }
            render_scopes.push(RenderScope {
                prefix: scope.prefix,
                source_dir: scope.root.strip_prefix(&docs_root)?.to_path_buf(),
                config: scope.config,
                nav: br.nav,
            });
            all_pages.extend(br.pages);
            list_pages.extend(br.list_pages);
            terms_pages.extend(br.terms_pages);
            merged_sidebar.extend(br.sidebar);
        }
        render_scopes.sort_by_key(|scope| std::cmp::Reverse(scope.prefix.len()));
        let source = DirSource::new(docs_root.clone());

        let engine = TemplateEngine::new(Some(&self.project_root), active_plugins, &config)?;

        let plugin_count = active_plugins.len();
        let has_redirects = active_plugins
            .iter()
            .any(|plugin| plugin.name() == "redirects");

        // Populate the per-page list of alternate-language versions.
        // Pages are considered translations of each other when they share a
        // `relative_path` and each has a `route.locale` set. Only runs in
        // i18n mode. (T-UI-4)
        populate_translations(&mut all_pages);
        populate_version_links(&mut all_pages, config.versions.as_ref());

        let sidebar_keys = BuiltSite::build_sidebar_index(&all_pages, &merged_sidebar);

        BuiltSite {
            config,
            project_root: Some(self.project_root.clone()),
            pages: all_pages,
            nav: merged_nav,
            sidebar: merged_sidebar,
            sidebar_keys,
            engine,
            static_assets: routing::static_asset_routes(&source, &render_scopes),
            scopes: render_scopes,
            source: Box::new(source),
            plugins: self.plugins.clone(),
            plugin_count,
            has_redirects,
            list_pages,
            terms_pages,
        }
        .validate()
    }
}

// ---------------------------------------------------------------------------
// EmbedNovel -- rust-embed-backed builder
// ---------------------------------------------------------------------------

/// Builder for constructing a documentation site from embedded assets.
///
/// # Usage
///
/// ```ignore
/// use novel_core::{Novel, EmbedNovel};
/// use rust_embed::Embed;
///
/// #[derive(Embed)]
/// #[folder = "docs/"]
/// struct Docs;
///
/// let site = EmbedNovel::<Docs>::new()
///     .title("My Embedded Docs")
///     .build()?;
/// ```
pub struct EmbedNovel<E: Embed> {
    config: SiteConfig,
    plugins: PluginRegistry,
    _marker: PhantomData<E>,
}

impl<E: Embed + Send + Sync + 'static> EmbedNovel<E> {
    pub fn new() -> Self {
        Self {
            config: SiteConfig::default(),
            plugins: PluginRegistry::default(),
            _marker: PhantomData,
        }
    }

    // -- builder setters ----------------------------------------------------

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.config.title = title.into();
        self
    }

    pub fn description(mut self, desc: impl Into<String>) -> Self {
        self.config.description = desc.into();
        self
    }

    pub fn base(mut self, base: impl Into<String>) -> Self {
        self.config.base = base.into();
        self
    }

    pub fn lang(mut self, lang: impl Into<String>) -> Self {
        self.config.lang = lang.into();
        self
    }

    pub fn output_dir(mut self, dir: impl Into<String>) -> Self {
        self.config.output_dir = dir.into();
        self
    }

    pub fn site_url(mut self, url: impl Into<String>) -> Self {
        self.config.site_url = Some(url.into());
        self
    }

    /// Replace the entire theme config.
    pub fn theme(mut self, theme: novel_shared::config::ThemeConfig) -> Self {
        self.config.theme = theme;
        self
    }

    /// Mutate the theme config in place via a closure.
    pub fn with_theme(mut self, f: impl FnOnce(&mut novel_shared::config::ThemeConfig)) -> Self {
        f(&mut self.config.theme);
        self
    }

    /// Replace the entire site config.
    pub fn config(mut self, config: SiteConfig) -> Self {
        self.config = config;
        self
    }

    /// Register a plugin.
    pub fn plugin(self, p: impl Plugin + 'static) -> Self {
        self.plugins.lock().items.push(Box::new(p));
        self
    }
}

impl<E: Embed + Send + Sync + 'static> Default for EmbedNovel<E> {
    fn default() -> Self {
        Self::new()
    }
}

impl<E: Embed + Send + Sync + 'static> Novel for EmbedNovel<E> {
    fn current_config(&self) -> &SiteConfig {
        &self.config
    }

    fn build(&mut self) -> Result<BuiltSite> {
        let mut config = self.config.clone();
        let mut registry = self.plugins.lock();
        registry.prepare_build(&mut config);
        let active_plugins = &registry.items;

        let source = EmbedSource::<E>::new();
        let br = build_pages(&source, &config, None, None, active_plugins)?;
        let engine = TemplateEngine::new(None, active_plugins, &config)?;

        let plugin_count = active_plugins.len();
        let has_redirects = active_plugins
            .iter()
            .any(|plugin| plugin.name() == "redirects");

        let pages = br.pages;
        let list_pages = br.list_pages;
        let terms_pages = br.terms_pages;

        let sidebar_keys = BuiltSite::build_sidebar_index(&pages, &br.sidebar);

        BuiltSite {
            config,
            project_root: None,
            static_assets: routing::static_asset_routes(&source, &[]),
            scopes: Vec::new(),
            pages,
            nav: br.nav,
            sidebar: br.sidebar,
            sidebar_keys,
            engine,
            source: Box::new(source),
            plugins: self.plugins.clone(),
            plugin_count,
            has_redirects,
            list_pages,
            terms_pages,
        }
        .validate()
    }
}

fn rewrite_base_links_in_html(html: &str, base: &str) -> String {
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

fn is_current_version(versions: &VersioningConfig, code: &str) -> bool {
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

fn version_route_prefix(versions: &VersioningConfig, version: &VersionConfig) -> String {
    if let Some(ref path) = version.path {
        return normalize_route_prefix(path);
    }
    if is_current_version(versions, &version.code) {
        String::new()
    } else {
        normalize_route_prefix(&format!("/{}", version.code.trim_matches('/')))
    }
}

fn matches_route_prefix(route: &str, prefix: &str) -> bool {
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

fn prefix_route(prefix: &str, route: &str) -> String {
    if prefix.is_empty() {
        return route.to_string();
    }
    if route == "/" {
        format!("{}/", prefix)
    } else {
        format!("{}{}", prefix, route)
    }
}

fn prefix_nav_items(nav: Vec<NavItem>, prefix: &str) -> Vec<NavItem> {
    nav.into_iter()
        .map(|mut item| {
            item.url = prefix_version_path(&item.url, prefix, &[]);
            if let Some(ref mut active_match) = item.active_match {
                *active_match = prefix_version_path(active_match, prefix, &[]);
            }
            item
        })
        .collect()
}

fn prefix_sidebar_map(
    sidebar: HashMap<String, Vec<SidebarItem>>,
    prefix: &str,
) -> HashMap<String, Vec<SidebarItem>> {
    if prefix.is_empty() {
        return sidebar;
    }
    sidebar
        .into_iter()
        .map(|(key, items)| {
            (
                prefix_route(prefix, &key),
                prefix_sidebar_items(items, prefix),
            )
        })
        .collect()
}

fn prefix_sidebar_items(items: Vec<SidebarItem>, prefix: &str) -> Vec<SidebarItem> {
    items
        .into_iter()
        .map(|item| match item {
            SidebarItem::Link { text, url } => SidebarItem::Link {
                text,
                url: prefix_version_path(&url, prefix, &[]),
            },
            SidebarItem::Group {
                text,
                collapsed,
                items,
            } => SidebarItem::Group {
                text,
                collapsed,
                items: prefix_sidebar_items(items, prefix),
            },
            SidebarItem::Divider => SidebarItem::Divider,
        })
        .collect()
}

fn apply_scope(
    result: &mut builder::BuildResult,
    scope: &scope::BuildScope<'_>,
    known_prefixes: &[String],
) {
    let prefix = &scope.prefix;
    result.nav = prefix_nav_items(std::mem::take(&mut result.nav), prefix);
    result.sidebar = prefix_sidebar_map(std::mem::take(&mut result.sidebar), prefix);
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
        if path == exact || path.starts_with(&nested) {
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
fn populate_translations(pages: &mut [PageData]) {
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
fn populate_version_links(pages: &mut [PageData], versions: Option<&VersioningConfig>) {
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

// ---------------------------------------------------------------------------
// BuiltSite -- the built result, usable for rendering / writing / serving
// ---------------------------------------------------------------------------

/// A fully-built documentation site.
///
/// Holds all page data, navigation, sidebar, and the template engine so that
/// pages can be rendered on demand or written to disk.
pub struct BuiltSite {
    config: SiteConfig,
    project_root: Option<PathBuf>,
    pages: Vec<PageData>,
    nav: Vec<NavItem>,
    scopes: Vec<RenderScope>,
    sidebar: HashMap<String, Vec<SidebarItem>>,
    /// Precomputed sidebar group key per page `route_path`. Built once by
    /// [`BuiltSite::build_sidebar_index`] after `pages` and `sidebar` are
    /// finalised so [`BuiltSite::render_page`] avoids an O(N·M) linear
    /// scan over all sidebar keys on every render. (T-PERF-3)
    sidebar_keys: HashMap<String, String>,
    engine: TemplateEngine,
    source: Box<dyn DocsSource>,
    static_assets: Vec<(String, String)>,
    plugins: PluginRegistry,
    plugin_count: usize,
    has_redirects: bool,
    list_pages: Vec<ListPage>,
    terms_pages: Vec<TermsPage>,
}

impl BuiltSite {
    // -- accessors ----------------------------------------------------------

    /// All built pages.
    pub fn pages(&self) -> &[PageData] {
        &self.pages
    }

    /// Find a page by its route path (e.g. `"/guide/intro"`).
    pub fn page(&self, route_path: &str) -> Option<&PageData> {
        self.pages.iter().find(|p| p.route.route_path == route_path)
    }

    /// Navigation items.
    pub fn nav(&self) -> &[NavItem] {
        &self.nav
    }

    /// Sidebar map (path-prefix -> items).
    pub fn sidebar(&self) -> &HashMap<String, Vec<SidebarItem>> {
        &self.sidebar
    }

    /// The resolved site config.
    pub fn config(&self) -> &SiteConfig {
        &self.config
    }

    /// Route paths generated during post-processing, such as collection lists
    /// and taxonomy term pages. These are rendered by [`BuiltSite::write_to`]
    /// but are not part of [`BuiltSite::pages`] because they do not originate
    /// from source content files.
    pub fn generated_route_paths(&self) -> impl Iterator<Item = &str> {
        self.list_pages
            .iter()
            .map(|page| page.route_path.as_str())
            .chain(self.terms_pages.iter().map(|page| page.route_path.as_str()))
    }

    // -- rendering ----------------------------------------------------------

    /// Render a single page to a full HTML string.
    ///
    /// Layout dispatch:
    /// 1. `layout: "home"` → home template
    /// 2. `layout: "page"` → full-width page template (no sidebar/TOC)
    /// 3. `layout: "blog"` → centered blog template with date header
    /// 4. Everything else → doc template (sidebar + TOC)
    pub fn render_page(&self, page: &PageData) -> Result<String> {
        let (config, nav) = self.render_context_for_route(&page.route.route_path);
        let layout = page.frontmatter.layout.as_deref();

        // Each branch returns a NovelResult<String>; `?` converts to anyhow
        // via the blanket From<E: std::error::Error> impl.
        let html = if layout == Some("home") {
            self.engine.render_home(page, config, nav)?
        } else if layout == Some("page") {
            self.engine.render_page_layout(page, config, nav)?
        } else if layout == Some("blog") {
            self.engine.render_blog(page, config, nav)?
        } else {
            let sidebar_items = self
                .sidebar_keys
                .get(&page.route.route_path)
                .and_then(|k| self.sidebar.get(k))
                .map(|v| v.as_slice())
                .unwrap_or(&[]);
            self.engine.render_doc(page, config, nav, sidebar_items)?
        };
        Ok(rewrite_base_links_in_html(&html, &self.config.base))
    }

    fn render_context_for_route(&self, route: &str) -> (&SiteConfig, &[NavItem]) {
        for scope in &self.scopes {
            if matches_route_prefix(route, &scope.prefix) {
                return (&scope.config, &scope.nav);
            }
        }
        (&self.config, &self.nav)
    }

    /// Pre-resolve the longest-prefix-match sidebar key for every page
    /// once, instead of doing the linear scan per render call.
    ///
    /// This is correct as long as the page list and sidebar are frozen at
    /// the time of the call — which is always the case inside `BuiltSite`.
    fn build_sidebar_index(
        pages: &[PageData],
        sidebar: &HashMap<String, Vec<SidebarItem>>,
    ) -> HashMap<String, String> {
        // Pre-sort keys by length descending so the first prefix match wins
        // (equivalent to the old longest-prefix search).
        let mut keys: Vec<&String> = sidebar.keys().collect();
        keys.sort_by_key(|k| std::cmp::Reverse(k.len()));
        let mut out = HashMap::with_capacity(pages.len());
        for page in pages {
            if let Some(k) = keys
                .iter()
                .find(|k| matches_route_prefix(&page.route.route_path, k))
            {
                out.insert(page.route.route_path.clone(), (*k).clone());
            }
        }
        out
    }

    /// Render the 404 page.
    pub fn render_404(&self) -> Result<String> {
        let html = self.engine.render_404(&self.config, &self.nav)?;
        Ok(rewrite_base_links_in_html(&html, &self.config.base))
    }

    // -- static assets ------------------------------------------------------

    /// CSS stylesheet content.
    pub fn css(&self) -> &'static str {
        CSS_CONTENT
    }

    /// JavaScript content.
    pub fn js(&self) -> &'static str {
        JS_CONTENT
    }

    // -- generated data -----------------------------------------------------

    /// Search index serialised to JSON.
    pub fn search_index_json(&self) -> Result<String> {
        let idx = generate_search_index(&self.pages);
        Ok(serde_json::to_string(&idx)?)
    }

    /// Sitemap XML (returns `None` when `site_url` is not configured).
    pub fn sitemap_xml(&self) -> Option<String> {
        let view = self.as_view();
        plugins::sitemap::generate_sitemap_xml(&view)
    }

    /// Atom/RSS feed XML (returns `None` when `site_url` is not configured).
    pub fn feed_xml(&self) -> Option<String> {
        let view = self.as_view();
        plugins::feed::generate_feed_xml(&view)
    }

    /// AI-readable documentation map, suitable for `/llms.txt`.
    pub fn llms_txt(&self) -> String {
        let view = self.as_view();
        plugins::llms_txt::generate_llms_txt(&view)
    }

    /// Full AI-readable documentation context, suitable for `/llms-full.txt`.
    pub fn llms_full_txt(&self) -> String {
        let view = self.as_view();
        plugins::llms_txt::generate_llms_full_txt(&view)
    }

    /// Create a `BuiltSiteView` for plugin consumption.
    fn as_view(&self) -> BuiltSiteView<'_> {
        BuiltSiteView {
            config: &self.config,
            pages: &self.pages,
            nav: &self.nav,
            sidebar: &self.sidebar,
            project_root: self.project_root.as_deref(),
        }
    }

    // -- write to disk ------------------------------------------------------

    /// Publish a complete generation. Rendering failures leave the previous output in place.
    pub fn write_to(&self, dir: impl AsRef<Path>) -> Result<()> {
        let output = dir.as_ref();
        if let Some(root) = &self.project_root {
            self.config.check_output_location(root, output)?;
        }
        fs_retry::publish(output, |stage| {
            let previous = build_summary::BuildSummary::read_previous(output);
            self.write_generation(stage, previous.as_ref())
        })?;
        info!("Build complete! Output: {}", output.display());
        Ok(())
    }

    fn write_generation(
        &self,
        output_dir: &Path,
        previous: Option<&build_summary::BuildSummary>,
    ) -> Result<()> {
        // Assets (with optional fingerprinting)
        let assets_dir = output_dir.join("assets");
        std::fs::create_dir_all(&assets_dir)?;

        let (css_filename, js_filename) = if self.config.asset_fingerprint {
            let css_hash = &format!("{:08x}", util::fnv1a(CSS_CONTENT.as_bytes()));
            let js_hash = &format!("{:08x}", util::fnv1a(JS_CONTENT.as_bytes()));
            let css_name = format!("style.{}.css", css_hash);
            let js_name = format!("main.{}.js", js_hash);
            (css_name, js_name)
        } else {
            ("style.css".to_string(), "main.js".to_string())
        };

        util::write_output(
            &assets_dir.join(&css_filename),
            CSS_CONTENT,
            "built-in stylesheet",
        )?;
        util::write_output(
            &assets_dir.join(&js_filename),
            JS_CONTENT,
            "built-in JavaScript",
        )?;

        // Explicit redirects replace the matching page. All other competing
        // producers (including two different redirect targets) are errors.
        let mut redirects = std::collections::HashSet::new();
        if self.has_redirects {
            for route in self.config.redirects.keys().chain(
                self.pages
                    .iter()
                    .filter(|p| p.frontmatter.redirect.is_some())
                    .map(|p| &p.route.route_path),
            ) {
                redirects.insert(route_to_file_path(output_dir, route)?);
            }
        }
        // Pages
        for page in &self.pages {
            let out_path = route_to_file_path(output_dir, &page.route.route_path)?;
            if redirects.contains(&out_path) {
                continue;
            }
            let html = self.render_page(page)?;
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            util::write_output(&out_path, html, &page.route.route_path)?;
            info!("Generated: {}", out_path.display());
        }

        // List pages (collections + taxonomy terms, paginated)
        for lp in &self.list_pages {
            let (config, nav) = self.render_context_for_route(&lp.route_path);
            let out_path = route_to_file_path(output_dir, &lp.route_path)?;
            if redirects.contains(&out_path) {
                continue;
            }
            let html = self.engine.render_list_with_template(
                &lp.template_name,
                lp.title.clone(),
                &lp.paginator,
                config,
                nav,
            )?;
            let html = rewrite_base_links_in_html(&html, &self.config.base);
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            util::write_output(&out_path, html, &lp.route_path)?;
            info!("Generated list: {}", out_path.display());
        }

        // Taxonomy overview pages
        for tp in &self.terms_pages {
            let (config, nav) = self.render_context_for_route(&tp.route_path);
            let out_path = route_to_file_path(output_dir, &tp.route_path)?;
            if redirects.contains(&out_path) {
                continue;
            }
            let html = self
                .engine
                .render_terms(tp.title.clone(), &tp.terms, config, nav)?;
            let html = rewrite_base_links_in_html(&html, &self.config.base);
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            util::write_output(&out_path, html, &tp.route_path)?;
            info!("Generated terms: {}", out_path.display());
        }

        // 404
        let html_404 = self.render_404()?;
        util::write_output(&output_dir.join("404.html"), html_404, "404 page")?;

        // Run plugin on_build_complete hooks
        let view = self.as_view();
        let mut registry = self.plugins.lock();
        for plugin in registry.for_output(&self.config, self.plugin_count) {
            let files = plugin.on_build_complete(&view);
            for (rel_path, contents) in files {
                let dest = util::safe_join_relative(output_dir, Path::new(&rel_path))?;
                if let Some(parent) = dest.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                util::write_output(&dest, contents, plugin.name())?;
                info!("Plugin '{}' generated: {}", plugin.name(), rel_path);
            }
        }

        drop(registry);

        // i18n root redirect
        if let Some(ref i18n) = self.config.i18n {
            let current_prefix = self
                .config
                .versions
                .as_ref()
                .and_then(|versions| {
                    versions
                        .items
                        .iter()
                        .find(|v| is_current_version(versions, &v.code))
                        .map(|v| version_route_prefix(versions, v))
                })
                .unwrap_or_default();
            let locale_url = |code: &str| {
                util::join_base_path(&self.config.base, &format!("{current_prefix}/{code}/"))
            };
            let mut locales: Vec<_> = i18n
                .locales
                .iter()
                .map(|locale| (locale.code.to_lowercase(), locale_url(&locale.code)))
                .collect();
            // Prefer a regional match over its more general language.
            locales.sort_by_key(|(code, _)| std::cmp::Reverse(code.len()));
            let locales_json = serde_json::to_string(&locales)?.replace('<', "\\u003c");
            let default_locale_url = locale_url(&i18n.default_locale);
            let default_locale_json =
                serde_json::to_string(&default_locale_url)?.replace('<', "\\u003c");
            let default_locale_html = util::html_escape(&default_locale_url);
            let redirect_html = format!(
                r#"<!DOCTYPE html>
<html>
<head>
<meta charset="UTF-8">
<script>
var lang = (navigator.language || navigator.userLanguage || '').toLowerCase();
var locales = {locales_json};
var match = locales.find(function(locale) {{ return lang === locale[0] || lang.startsWith(locale[0] + '-'); }});
window.location.replace(match ? match[1] : {default_locale_json});
</script>
<meta http-equiv="refresh" content="0; url={default_locale_html}">
</head>
<body><p>Redirecting...</p></body>
</html>"#,
                locales_json = locales_json,
                default_locale_json = default_locale_json,
                default_locale_html = default_locale_html,
            );
            util::write_output(
                &output_dir.join("index.html"),
                redirect_html,
                "locale redirect",
            )?;
        }

        // Sass + image asset pipelines (no-op when feature/config disabled)
        if let Some(ref root) = self.project_root {
            assets::sass::compile(&self.config.sass, root, output_dir)?;
            let docs_root = self.config.docs_root_checked(root)?;
            assets::images::process(&self.config.images, &docs_root, output_dir)?;
        }

        // Static assets from docs source
        self.copy_static_assets(output_dir)?;

        // Build summary: walk dist/, count + size everything, print, persist.
        // Failures here are non-fatal — the build itself already succeeded.
        // (F3)
        if output_dir.join(build_summary::META_FILE).exists() {
            anyhow::bail!(
                "Conflicting output {} is reserved for the build summary",
                build_summary::META_FILE
            );
        }
        let summary = build_summary::BuildSummary::collect(output_dir);
        let block = summary.render(previous);
        for line in block.lines() {
            info!("{}", line);
        }
        if let Err(e) = summary.write(output_dir) {
            tracing::debug!("Could not write .novel-build.json: {e}");
        }

        Ok(())
    }

    /// Convenience: write to the configured `output_dir` relative to `project_root`.
    pub fn write_to_default_output(&self) -> Result<()> {
        let dir = match &self.project_root {
            Some(root) => self.config.output_dir_checked(root)?,
            None => self.config.output_dir_checked(Path::new("."))?,
        };
        self.write_to(dir)
    }

    /// Copy non-content, non-meta static assets from the docs source.
    fn copy_static_assets(&self, output_dir: &Path) -> Result<()> {
        for (file_path, route) in &self.static_assets {
            let data = self.source.read_bytes(file_path)?;
            let dest = util::safe_join_relative(output_dir, Path::new(route))?;
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            util::write_output(&dest, data, file_path)?;
        }
        Ok(())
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
        let versions = novel_shared::config::VersioningConfig {
            current: "v2".to_string(),
            items: vec![
                novel_shared::config::VersionConfig {
                    code: "v2".to_string(),
                    label: "2.0".to_string(),
                    dir: "v2".to_string(),
                    path: None,
                },
                novel_shared::config::VersionConfig {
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
