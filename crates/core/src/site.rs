mod validation;

use std::collections::HashMap;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use rust_embed::Embed;
use tracing::info;

use crate::builder::{build_pages, route_to_file_path};
use crate::config::SiteConfig;
use crate::model::navigation::{NavItem, SidebarItem};
use crate::model::page::PageData;
use crate::plugin::{BuiltSiteView, Plugin, PluginRegistry};
use crate::post_process::{ListPage, TermsPage};
use crate::scope::{
    RenderScope, apply_scope, is_current_version, matches_route_prefix, populate_translations,
    populate_version_links, rewrite_base_links_in_html, version_route_prefix,
};
use crate::search::generate_search_index;
use crate::source::{DirSource, DocsSource, EmbedSource};
use crate::template::{TemplateEngine, TemplateRenderer};
use crate::{assets, build_summary, fs_retry, git_dates, plugins, routing, scope, util};

/// Clean the configured output, coordinating with any concurrent publication.
pub fn clean_output(config: &SiteConfig, project_root: &Path) -> Result<()> {
    let output = crate::project::output_dir(config, project_root)?;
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
/// use novel_core::{DirNovel, Novel};
/// let site = DirNovel::load(".")?.build()?;
/// site.write_to("dist")?;
/// # Ok::<(), anyhow::Error>(())
/// ```
///
/// **As a library**
/// ```no_run
/// use novel_core::{DirNovel, Novel};
/// let site = DirNovel::new("docs").title("My API Docs").build()?;
///
/// if let Some(page) = site.page("/guide/intro") {
///     let html = site.render_page(page)?;
/// }
/// # Ok::<(), anyhow::Error>(())
/// ```
pub struct DirNovel {
    renderer: Option<Arc<dyn TemplateRenderer>>,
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
            renderer: None,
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
            renderer: None,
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
    pub fn theme(mut self, theme: crate::config::ThemeConfig) -> Self {
        self.config.theme = theme;
        self
    }

    /// Mutate the theme config in place via a closure.
    pub fn with_theme(mut self, f: impl FnOnce(&mut crate::config::ThemeConfig)) -> Self {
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

    /// Append the same output plugins, in the same order, as the standalone CLI.
    pub fn with_standard_plugins(self) -> Self {
        self.plugins
            .lock()
            .items
            .extend(plugins::standard_plugins());
        self
    }

    /// Use this renderer for every build, overriding the configured template engine.
    pub fn with_renderer(mut self, renderer: impl TemplateRenderer + 'static) -> Self {
        self.renderer = Some(Arc::new(renderer));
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

        let docs_root = crate::project::docs_root(&config, &self.project_root)?;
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

        let engine = TemplateEngine::for_build(
            Some(&self.project_root),
            active_plugins,
            &config,
            self.renderer.clone(),
        )?;

        let plugin_count = active_plugins.len();
        let has_redirects = active_plugins.iter().any(|plugin| {
            plugin
                .outputs()
                .contains(&crate::plugin::SiteOutput::Redirects)
        });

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
        .finish_build(active_plugins)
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
    renderer: Option<Arc<dyn TemplateRenderer>>,
    config: SiteConfig,
    plugins: PluginRegistry,
    _marker: PhantomData<E>,
}

impl<E: Embed + Send + Sync + 'static> EmbedNovel<E> {
    pub fn new() -> Self {
        Self {
            config: SiteConfig::default(),
            plugins: PluginRegistry::default(),
            renderer: None,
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
    pub fn theme(mut self, theme: crate::config::ThemeConfig) -> Self {
        self.config.theme = theme;
        self
    }

    /// Mutate the theme config in place via a closure.
    pub fn with_theme(mut self, f: impl FnOnce(&mut crate::config::ThemeConfig)) -> Self {
        f(&mut self.config.theme);
        self
    }

    /// Replace the entire site config.
    pub fn config(mut self, config: SiteConfig) -> Self {
        self.config = config;
        self
    }

    /// Append the same output plugins, in the same order, as the standalone CLI.
    pub fn with_standard_plugins(self) -> Self {
        self.plugins
            .lock()
            .items
            .extend(plugins::standard_plugins());
        self
    }

    /// Use this renderer for every build, overriding the configured template engine.
    pub fn with_renderer(mut self, renderer: impl TemplateRenderer + 'static) -> Self {
        self.renderer = Some(Arc::new(renderer));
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
        let engine =
            TemplateEngine::for_build(None, active_plugins, &config, self.renderer.clone())?;

        let plugin_count = active_plugins.len();
        let has_redirects = active_plugins.iter().any(|plugin| {
            plugin
                .outputs()
                .contains(&crate::plugin::SiteOutput::Redirects)
        });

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
        .finish_build(active_plugins)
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
    /// Notify plugins only after every scope is assembled and the full site passes validation.
    fn finish_build(self, plugins: &[Box<dyn Plugin>]) -> Result<Self> {
        let site = self.validate()?;
        for page in &site.pages {
            for plugin in plugins {
                plugin.on_page_built(page);
            }
        }
        Ok(site)
    }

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
        let idx = generate_search_index(self.as_view().content_pages());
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
            has_redirects: self.has_redirects,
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
            crate::project::check_output_location(&self.config, root, output)?;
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
            let docs_root = crate::project::docs_root(&self.config, root)?;
            assets::images::process(&self.config.images, &docs_root, output_dir)?;
        }

        // Static assets from docs source
        self.copy_static_assets(output_dir)?;
        if self.engine.has_manifest(&self.config) {
            let worker = plugins::pwa::generate_service_worker(&view, output_dir)?;
            util::write_output(&output_dir.join("service-worker.js"), worker, "pwa")?;
        }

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
            Some(root) => crate::project::output_dir(&self.config, root)?,
            None => crate::project::output_dir(&self.config, Path::new("."))?,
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
