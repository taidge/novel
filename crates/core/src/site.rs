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
use crate::source::{DirSource, DocsSource, EmbedSource, Input};
use crate::template::{TemplateEngine, TemplateRenderer};
use crate::{assets, build_summary, fs_retry, git_dates, plugins, routing, scope, util};

/// Clean the configured output, coordinating with any concurrent publication.
pub fn clean_output(config: &SiteConfig, project_root: &Path) -> Result<()> {
    let output = crate::project::output_dir(config, project_root)?;
    fs_retry::clean(&output, project_root)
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
pub type DirNovel = SiteBuilder<DirSource>;

/// A builder shares one pipeline for disk and embedded documentation.
pub struct SiteBuilder<S> {
    source: S,
    source_dir: String,
    renderer: Option<Arc<dyn TemplateRenderer>>,
    config: SiteConfig,
    project_root: Option<PathBuf>,
    plugins: PluginRegistry,
}

impl DirNovel {
    /// Create from a docs directory with default config.
    ///
    /// `docs_dir` is the directory containing `.md` files.
    /// The project root is set to its parent (or `.` if it has none).
    pub fn new(docs_dir: impl AsRef<Path>) -> Self {
        let path = docs_dir.as_ref();
        let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        let docs_dir = absolute.as_path();
        let project_root = docs_dir.parent().unwrap_or(Path::new(".")).to_path_buf();
        let root_rel = docs_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();

        let config = SiteConfig {
            docs_dir: root_rel,
            ..SiteConfig::default()
        };
        Self::from_source(DirSource(docs_dir.to_owned()), Some(project_root), config)
    }

    /// Load from a project root that contains `novel.toml`.
    pub fn load(project_root: impl AsRef<Path>) -> Result<Self> {
        let project_root = project_root.as_ref().to_path_buf();
        let config = SiteConfig::load(&project_root)?;
        let source = DirSource(crate::project::docs_root(&config, &project_root)?);
        Ok(Self::from_source(source, Some(project_root), config))
    }
}

impl<S> SiteBuilder<S> {
    fn from_source(source: S, project_root: Option<PathBuf>, config: SiteConfig) -> Self {
        Self {
            source,
            source_dir: config.docs_dir.clone(),
            config,
            project_root,
            plugins: PluginRegistry::default(),
            renderer: None,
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

    /// Replace settings without changing the input selected at construction.
    pub fn config(mut self, mut config: SiteConfig) -> Self {
        config.docs_dir.clone_from(&self.source_dir);
        self.config = config;
        self
    }

    /// Mutable access to the site config (for in-place tweaks before build).
    pub fn config_mut(&mut self) -> &mut SiteConfig {
        &mut self.config
    }

    /// Append the same output plugins, in the same order, as the standalone CLI.
    pub fn with_standard_plugins(mut self) -> Self {
        plugins::register_standard(&mut self.plugins);
        self
    }

    /// Use this renderer for every build, overriding the configured template engine.
    pub fn with_renderer(mut self, renderer: impl TemplateRenderer + 'static) -> Self {
        self.renderer = Some(Arc::new(renderer));
        self
    }

    /// Create one plugin per build. The resulting site owns that instance for every write.
    /// Keep mutable build state inside the factory, sharing only intentional external observers.
    pub fn plugin<P: Plugin + 'static>(
        mut self,
        make: impl Fn() -> P + Send + Sync + 'static,
    ) -> Self {
        self.plugins.register(make);
        self
    }
}

impl<S: Input + 'static> Novel for SiteBuilder<S> {
    fn current_config(&self) -> &SiteConfig {
        &self.config
    }

    fn build(&mut self) -> Result<BuiltSite> {
        let mut config = self.config.clone();
        let active_plugins = self.plugins.prepare_build(&mut config)?;

        config.docs_dir.clone_from(&self.source_dir);
        let source = &self.source;
        let docs_root = source.root();
        let mut files = source.list_files()?;
        files.sort_unstable();
        let git_dates =
            docs_root.map(|root| git_dates::GitDates::load(root, config.theme.show_git_updated_at));
        let mut all_pages = Vec::new();
        let mut embedded_files = std::collections::BTreeSet::new();
        let mut merged_nav = Vec::new();
        let mut merged_sidebar = HashMap::new();

        let scopes = scope::build_scopes(&config)?;
        let known_prefixes: Vec<String> = scopes
            .iter()
            .map(|s| s.prefix.clone())
            .filter(|p| !p.is_empty())
            .collect();
        let mut render_scopes = Vec::new();
        let mut list_pages = Vec::new();
        let mut terms_pages = Vec::new();
        for scope in scopes {
            let scoped = DocsSource::new(source, &scope.root, &files)?;
            let physical = docs_root.map(|root| root.join(&scope.root));
            let mut br = build_pages(
                &scoped,
                &scope,
                self.project_root.as_deref(),
                physical.as_deref(),
                &active_plugins,
            )?;
            if let (Some(dates), Some(root)) = (&git_dates, &physical) {
                dates.apply(root, &mut br.pages);
            }
            // The root redirect can choose any language in the current version.
            // Require a published landing page for each of its possible targets.
            if scope.locale.is_some()
                && scope.version.is_none_or(|v| {
                    config
                        .versions
                        .as_ref()
                        .is_some_and(|settings| is_current_version(settings, &v.code))
                })
            {
                anyhow::ensure!(
                    br.pages.iter().any(|p| p.route.route_path == "/")
                        || br.list_pages.iter().any(|p| p.paginator.route_path == "/")
                        || br.terms_pages.iter().any(|p| p.route_path == "/")
                        || scoped.exists("index.html"),
                    "Missing published landing page for locale redirect to {}/ (source: {})",
                    scope.prefix,
                    scope.root.display()
                );
            }
            apply_scope(&mut br, &scope, &known_prefixes);
            if scope.default || render_scopes.is_empty() {
                merged_nav = br.nav.clone();
            }
            render_scopes.push(RenderScope {
                prefix: scope.prefix,
                source_dir: scope.root,
                config: scope.config,
                nav: br.nav,
            });
            embedded_files.extend(br.embedded_files);
            all_pages.extend(br.pages);
            list_pages.extend(br.list_pages);
            terms_pages.extend(br.terms_pages);
            merged_sidebar.extend(br.sidebar);
        }
        render_scopes.sort_by_key(|scope| std::cmp::Reverse(scope.prefix.len()));

        let engine = TemplateEngine::for_build(
            self.project_root.as_deref(),
            &active_plugins,
            &config,
            self.renderer.clone(),
            crate::data::load_source_data(source, &files)?,
        )?;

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

        let static_assets = assets::capture(
            source,
            self.project_root.as_deref(),
            &config,
            routing::static_asset_routes(files, &render_scopes),
        )?;
        BuiltSite {
            config,
            project_root: self.project_root.clone(),
            pages: all_pages,
            embedded_files,
            nav: merged_nav,
            sidebar: merged_sidebar,
            sidebar_keys,
            engine,
            static_assets,
            scopes: render_scopes,
            plugins: active_plugins,
            has_redirects,
            list_pages,
            terms_pages,
        }
        .finish_build()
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
pub type EmbedNovel<E> = SiteBuilder<EmbedSource<E>>;

impl<E: Embed + Send + Sync + 'static> EmbedNovel<E> {
    pub fn new() -> Self {
        Self::from_source(EmbedSource(PhantomData), None, SiteConfig::default())
    }
}

impl<E: Embed + Send + Sync + 'static> Default for EmbedNovel<E> {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// BuiltSite -- the built result, usable for rendering / writing / serving
// ---------------------------------------------------------------------------

/// A borrowed page of any kind, identified by a site-relative route.
#[derive(Clone, Copy)]
pub enum SitePage<'a> {
    /// A source document or a virtual page contributed by a plugin.
    Content(&'a PageData),
    /// A page of a collection, series, archive or taxonomy term.
    List(&'a ListPage),
    /// A taxonomy overview.
    Terms(&'a TermsPage),
}

impl<'a> From<&'a PageData> for SitePage<'a> {
    fn from(page: &'a PageData) -> Self {
        Self::Content(page)
    }
}

impl<'a> SitePage<'a> {
    /// Canonical route including any language and version, before the deployment base.
    pub fn route_path(self) -> &'a str {
        match self {
            Self::Content(p) => &p.route.route_path,
            Self::List(p) => &p.paginator.route_path,
            Self::Terms(p) => &p.route_path,
        }
    }

    /// Display title of this page.
    pub fn title(self) -> &'a str {
        match self {
            Self::Content(p) => &p.title,
            Self::List(p) => &p.title,
            Self::Terms(p) => &p.title,
        }
    }
}

/// A fully-built documentation site.
///
/// Holds all page data, navigation, sidebar, and the template engine so that
/// pages can be rendered on demand or written to disk.
pub struct BuiltSite {
    config: SiteConfig,
    project_root: Option<PathBuf>,
    pages: Vec<PageData>,
    embedded_files: std::collections::BTreeSet<PathBuf>,
    nav: Vec<NavItem>,
    scopes: Vec<RenderScope>,
    sidebar: HashMap<String, Vec<SidebarItem>>,
    /// Precomputed sidebar group key per page `route_path`. Built once by
    /// [`BuiltSite::build_sidebar_index`] after `pages` and `sidebar` are
    /// finalised so [`BuiltSite::render_page`] avoids an O(N·M) linear
    /// scan over all sidebar keys on every render. (T-PERF-3)
    sidebar_keys: HashMap<String, String>,
    engine: TemplateEngine,
    static_assets: Vec<assets::StaticAsset>,
    plugins: Vec<Box<dyn Plugin>>,
    has_redirects: bool,
    list_pages: Vec<ListPage>,
    terms_pages: Vec<TermsPage>,
}

impl BuiltSite {
    /// Notify plugins only after every scope is assembled and the full site passes validation.
    fn finish_build(self) -> Result<Self> {
        let site = self.validate()?;
        for page in &site.pages {
            for plugin in &site.plugins {
                crate::plugin::notify_page(plugin.as_ref(), page, &site.scopes)?;
            }
        }
        Ok(site)
    }

    // -- accessors ----------------------------------------------------------

    /// Canonical paths of files read by Markdown file embeds in published pages.
    pub fn embedded_files(&self) -> impl Iterator<Item = &Path> {
        self.embedded_files.iter().map(PathBuf::as_path)
    }

    /// All content and generated pages, before redirect overrides.
    /// Static assets, aliases, the 404 fallback and plugin files have no page model.
    pub fn routes(&self) -> impl Iterator<Item = SitePage<'_>> {
        self.pages
            .iter()
            .map(SitePage::Content)
            .chain(self.generated_pages())
    }

    /// Look up any page by site-relative path. A trailing slash is optional.
    pub fn route(&self, path: &str) -> Option<SitePage<'_>> {
        if !path.starts_with('/') || path.contains("//") {
            return None;
        }
        let key = path.trim_end_matches('/');
        self.routes()
            .find(|page| page.route_path().trim_end_matches('/') == key)
    }

    /// All content pages, including plugin-generated virtual documents.
    pub fn pages(&self) -> &[PageData] {
        &self.pages
    }

    /// Find a content page by its exact route path (e.g. `"/guide/intro"`).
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

    fn generated_pages(&self) -> impl Iterator<Item = SitePage<'_>> {
        self.list_pages
            .iter()
            .map(SitePage::List)
            .chain(self.terms_pages.iter().map(SitePage::Terms))
    }

    /// Route paths of lists and taxonomy overviews.
    pub fn generated_route_paths(&self) -> impl Iterator<Item = &str> {
        self.generated_pages().map(SitePage::route_path)
    }

    // -- rendering ----------------------------------------------------------

    /// Render a [route](Self::route) or a [content page](Self::page) with the
    /// same scoped templates, navigation and deployment links as [publication](Self::write_to).
    pub fn render_page<'a>(&self, page: impl Into<SitePage<'a>>) -> Result<String> {
        let page = page.into();
        let (config, nav) = self.render_context_for_route(page.route_path());
        let html = match page {
            SitePage::Content(p) => match p.frontmatter.layout.as_deref() {
                Some("home") => self.engine.render_home(p, config, nav)?,
                Some("page") => self.engine.render_page_layout(p, config, nav)?,
                Some("blog") => self.engine.render_blog(p, config, nav)?,
                _ => {
                    let sidebar = self
                        .sidebar_keys
                        .get(&p.route.route_path)
                        .and_then(|key| self.sidebar.get(key))
                        .map(Vec::as_slice)
                        .unwrap_or_default();
                    self.engine.render_doc(p, config, nav, sidebar)?
                }
            },
            SitePage::List(p) => self.engine.render_list_with_template(
                &p.template_name,
                p.title.clone(),
                &p.paginator,
                config,
                nav,
            )?,
            SitePage::Terms(p) => {
                self.engine
                    .render_terms(p.title.clone(), &p.terms, config, nav)?
            }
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

    /// Exercise the renderers, output hooks and asset writers in a disposable
    /// directory. This does not publish or touch the configured destination.
    /// As with `write_to`, plugins run their normal output callbacks.
    pub fn check_output(&self) -> Result<()> {
        let scratch = tempfile::tempdir()?;
        self.write_generation(scratch.path(), None)
    }

    /// Publish a complete generation. Rendering failures leave the previous output in place.
    pub fn write_to(&self, dir: impl AsRef<Path>) -> Result<()> {
        let output = dir.as_ref();
        if let Some(root) = &self.project_root {
            crate::project::check_output_location(&self.config, root, output)?;
        }
        fs_retry::publish(output, self.project_root.as_deref(), |stage| {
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
        for page in self.routes() {
            let out_path = route_to_file_path(output_dir, page.route_path())?;
            if redirects.contains(&out_path) {
                continue;
            }
            let html = self.render_page(page)?;
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            util::write_output(&out_path, html, page.route_path())?;
            info!("Generated: {}", out_path.display());
        }

        // 404
        let html_404 = self.render_404()?;
        util::write_output(&output_dir.join("404.html"), html_404, "404 page")?;

        // Generate plugin output files
        let view = self.as_view();
        for plugin in &self.plugins {
            let files = crate::plugin::output_files(plugin.as_ref(), &view)?;
            for (rel_path, contents) in files {
                let dest = util::safe_join_relative(output_dir, Path::new(&rel_path))?;
                if let Some(parent) = dest.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                util::write_output(&dest, contents, plugin.name())?;
                info!("Plugin '{}' generated: {}", plugin.name(), rel_path);
            }
        }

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
        for assets::StaticAsset {
            file_path,
            route,
            data,
        } in &self.static_assets
        {
            let dest = util::safe_join_relative(output_dir, Path::new(route))?;
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            util::write_output(&dest, data, file_path)?;
        }
        Ok(())
    }
}
