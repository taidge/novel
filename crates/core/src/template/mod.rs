#[cfg(feature = "handlebars")]
mod handlebars_engine;
mod minijinja_engine;
#[cfg(feature = "tera")]
mod tera_engine;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;

use crate::config::SiteConfig;
use crate::error::{NovelError, NovelResult};
use crate::model::navigation::{NavItem, SidebarItem};
use crate::model::page::{PageData, TocItem};
pub use crate::pagination::{PageRef, Paginator};
use crate::plugin::Plugin;
use crate::{CSS_CONTENT, JS_CONTENT};

/// Item shown on a taxonomy overview (`terms.html`).
#[derive(Serialize, Clone)]
pub struct TermSummary {
    pub name: String,
    pub slug: String,
    pub url: String,
    pub count: usize,
}

/// Text used by the built-in layouts. Custom templates can use the same labels.
#[derive(Serialize)]
pub struct UiText {
    pub skip: &'static str,
    pub menu: &'static str,
    pub dismiss: &'static str,
    pub version: &'static str,
    pub source: &'static str,
    pub theme: &'static str,
    pub top: &'static str,
    pub search: &'static str,
    pub breadcrumb: &'static str,
    pub previous: &'static str,
    pub next: &'static str,
    pub toc: &'static str,
    pub minutes: &'static str,
    pub home: &'static str,
    pub newer: &'static str,
    pub older: &'static str,
    pub page: &'static str,
    pub items: &'static str,
    pub edit: &'static str,
    pub updated: &'static str,
    pub not_found: &'static str,
}

const ENGLISH: UiText = UiText {
    skip: "Skip to content",
    menu: "Toggle navigation",
    dismiss: "Dismiss",
    version: "Documentation version",
    source: "Source code",
    theme: "Toggle theme",
    top: "Back to top",
    search: "Search docs…",
    breadcrumb: "Breadcrumb",
    previous: "Previous",
    next: "Next",
    toc: "On this page",
    minutes: "min read",
    home: "Go Home",
    newer: "Newer",
    older: "Older",
    page: "Page",
    items: "items",
    edit: "Edit this page",
    updated: "Last updated",
    not_found: "Page not found",
};

const CHINESE: UiText = UiText {
    skip: "跳至正文",
    menu: "切换导航",
    dismiss: "关闭",
    version: "文档版本",
    source: "源代码",
    theme: "切换主题",
    top: "返回顶部",
    search: "搜索文档…",
    breadcrumb: "面包屑导航",
    previous: "上一篇",
    next: "下一篇",
    toc: "本页目录",
    minutes: "分钟阅读",
    home: "返回首页",
    newer: "较新",
    older: "较早",
    page: "页",
    items: "项",
    edit: "编辑此页",
    updated: "最近更新",
    not_found: "找不到页面",
};

/// Serializable render context passed to all template engines.
#[derive(Serialize)]
pub struct RenderContext<'a> {
    pub site: &'a SiteConfig,
    pub ui: &'static UiText,
    pub base_url: String,
    pub page: Option<&'a PageData>,
    pub nav: &'a [NavItem],
    pub sidebar: &'a [SidebarItem],
    pub toc: &'a [TocItem],
    pub edit_url: Option<String>,
    pub markdown_url: Option<String>,
    pub edit_text: &'a str,
    pub git_updated_text: &'a str,
    pub theme_css_overrides: Option<String>,
    pub custom_css_content: Option<String>,
    pub asset_css: &'a str,
    pub asset_js: &'a str,
    pub not_found_title: &'a str,
    pub not_found_message: &'a str,
    /// Site-wide data loaded from `<docs>/data/`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site_data: Option<&'a serde_json::Value>,
    /// Pagination data for list / term pages
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paginator: Option<&'a Paginator>,
    /// Term list for taxonomy overview pages
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terms: Option<&'a [TermSummary]>,
    /// Title for list / term / terms pages
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list_title: Option<String>,
}

/// Trait for pluggable template engine backends.
///
/// Pass an implementation to [`DirNovel::with_renderer`](crate::DirNovel::with_renderer)
/// or [`EmbedNovel::with_renderer`](crate::EmbedNovel::with_renderer) to render a site.
/// The renderer receives a template name and a serializable context,
/// and must return the rendered HTML string.
///
/// Implementors should map their engine-specific error types into
/// [`NovelError::Template`] (a `String` payload) so that callers see a
/// uniform error surface.
pub trait TemplateRenderer: Send + Sync {
    fn render(&self, template_name: &str, ctx: &RenderContext) -> NovelResult<String>;
}

/// HTML template engine — public API wrapping a pluggable [`TemplateRenderer`].
pub struct TemplateEngine {
    renderer: Arc<dyn TemplateRenderer>,
    project_root: Option<PathBuf>,
    css_filename: String,
    js_filename: String,
    site_data: serde_json::Value,
}

impl TemplateEngine {
    /// Create a new template engine.
    ///
    /// The `config.template_engine` field selects the backend:
    /// - `"minijinja"` (default) — Jinja2-compatible
    /// - `"tera"` — requires the `tera` feature
    /// - `"handlebars"` — requires the `handlebars` feature
    pub fn new(
        project_root: Option<&Path>,
        plugins: &[Box<dyn Plugin>],
        config: &SiteConfig,
    ) -> NovelResult<Self> {
        Self::for_build(project_root, plugins, config, None)
    }

    pub(crate) fn for_build(
        project_root: Option<&Path>,
        plugins: &[Box<dyn Plugin>],
        config: &SiteConfig,
        custom: Option<Arc<dyn TemplateRenderer>>,
    ) -> NovelResult<Self> {
        config
            .validate_assets()
            .map_err(|error| NovelError::Config(error.to_string()))?;
        if !config.sass.entries.is_empty() && (!cfg!(feature = "sass") || project_root.is_none()) {
            return Err(NovelError::Config(
                "sass.entries requires the sass feature and a filesystem project".into(),
            ));
        }
        if !config.images.sizes.is_empty() && (!cfg!(feature = "images") || project_root.is_none())
        {
            return Err(NovelError::Config(
                "images.sizes requires the images feature and a filesystem project".into(),
            ));
        }
        let renderer: Arc<dyn TemplateRenderer> = match (custom, config.template_engine.as_str()) {
            (Some(renderer), _) => renderer,
            (None, "minijinja" | "") => Arc::new(minijinja_engine::MiniJinjaRenderer::new(
                project_root,
                plugins,
                config,
            )?),
            #[cfg(feature = "tera")]
            (None, "tera") => Arc::new(tera_engine::TeraRenderer::new(project_root, &config.base)?),
            #[cfg(feature = "handlebars")]
            (None, "handlebars") => {
                Arc::new(handlebars_engine::HandlebarsRenderer::new(project_root)?)
            }
            (None, other) => {
                // `cfg` attributes on `vec!` elements are stable and avoid
                // both the `useless_vec` warning (which fires if we build
                // the list from a single-element vec) and the
                // `vec_init_then_push` warning (which fires if we build it
                // from `Vec::new()` + `.push`).
                let supported: Vec<&str> = vec![
                    "minijinja",
                    #[cfg(feature = "tera")]
                    "tera",
                    #[cfg(feature = "handlebars")]
                    "handlebars",
                ];
                return Err(NovelError::Config(format!(
                    "Unknown template engine '{}'. Supported: {}",
                    other,
                    supported.join(", ")
                )));
            }
        };

        let (css_filename, js_filename) = if config.asset_fingerprint {
            let css_hash = format!("{:08x}", crate::util::fnv1a(CSS_CONTENT.as_bytes()));
            let js_hash = format!("{:08x}", crate::util::fnv1a(JS_CONTENT.as_bytes()));
            (
                format!("style.{}.css", css_hash),
                format!("main.{}.js", js_hash),
            )
        } else {
            ("style.css".to_string(), "main.js".to_string())
        };

        // Load data files from <project_root>/<docs_root>/data/ if available.
        let site_data = match project_root {
            Some(root) => {
                let docs_root = crate::project::docs_root(config, root)
                    .map_err(|e| NovelError::Config(e.to_string()))?;
                crate::data::load_data(&docs_root)?
            }
            None => serde_json::Value::Object(Default::default()),
        };

        Ok(Self {
            renderer,
            project_root: project_root.map(|p| p.to_path_buf()),
            css_filename,
            js_filename,
            site_data,
        })
    }

    // -- context helpers (engine-agnostic) ----------------------------------

    fn css_overrides(config: &SiteConfig) -> Option<String> {
        if config.theme.colors.is_empty() {
            return None;
        }
        let css: String = config
            .theme
            .colors
            .iter()
            .map(|(k, v)| format!("--{}: {};", k, v))
            .collect::<Vec<_>>()
            .join(" ");
        Some(css)
    }

    fn custom_css_content(&self, config: &SiteConfig) -> Option<String> {
        let css_path = config.theme.custom_css.as_deref()?;
        let full_path = match &self.project_root {
            Some(root) => crate::util::safe_join_relative(root, Path::new(css_path)).ok()?,
            None => crate::util::safe_join_relative(Path::new("."), Path::new(css_path)).ok()?,
        };
        std::fs::read_to_string(full_path).ok()
    }

    fn base_context<'a>(&'a self, config: &'a SiteConfig, nav: &'a [NavItem]) -> RenderContext<'a> {
        let language = config.lang.split('-').next().unwrap_or_default();
        let ui = if language.eq_ignore_ascii_case("zh") {
            &CHINESE
        } else {
            &ENGLISH
        };
        RenderContext {
            site: config,
            base_url: crate::util::join_base_path(&config.base, "/"),
            ui,
            page: None,
            nav,
            sidebar: &[],
            toc: &[],
            edit_url: None,
            markdown_url: None,
            edit_text: config.theme.edit_text.as_deref().unwrap_or(ui.edit),
            git_updated_text: config
                .theme
                .git_updated_text
                .as_deref()
                .unwrap_or(ui.updated),
            theme_css_overrides: Self::css_overrides(config),
            custom_css_content: self.custom_css_content(config),
            asset_css: &self.css_filename,
            asset_js: &self.js_filename,
            not_found_title: config.theme.not_found_title.as_deref().unwrap_or("404"),
            not_found_message: config
                .theme
                .not_found_message
                .as_deref()
                .unwrap_or(ui.not_found),
            paginator: None,
            terms: None,
            list_title: None,
            site_data: Some(&self.site_data),
        }
    }

    /// Render a list / term page using a paginator.
    pub fn render_list(
        &self,
        title: String,
        paginator: &Paginator,
        config: &SiteConfig,
        nav: &[NavItem],
    ) -> NovelResult<String> {
        self.render_list_with_template("list.html", title, paginator, config, nav)
    }

    pub fn render_list_with_template(
        &self,
        template_name: &str,
        title: String,
        paginator: &Paginator,
        config: &SiteConfig,
        nav: &[NavItem],
    ) -> NovelResult<String> {
        let mut ctx = self.base_context(config, nav);
        ctx.paginator = Some(paginator);
        ctx.list_title = Some(title);
        self.renderer.render(template_name, &ctx)
    }

    /// Render a taxonomy overview page (e.g. /tags/).
    pub fn render_terms(
        &self,
        title: String,
        terms: &[TermSummary],
        config: &SiteConfig,
        nav: &[NavItem],
    ) -> NovelResult<String> {
        let mut ctx = self.base_context(config, nav);
        ctx.terms = Some(terms);
        ctx.list_title = Some(title);
        self.renderer.render("terms.html", &ctx)
    }

    // -- public render methods ----------------------------------------------
    //
    // These return [`NovelResult`] internally; the public `BuiltSite` API
    // converts back to `anyhow::Result` at the boundary via `?` (anyhow's
    // blanket `From<E: std::error::Error>` impl).

    pub fn render_doc(
        &self,
        page: &PageData,
        config: &SiteConfig,
        nav: &[NavItem],
        sidebar: &[SidebarItem],
    ) -> NovelResult<String> {
        let mut ctx = self.base_context(config, nav);
        ctx.page = Some(page);
        ctx.sidebar = sidebar;
        ctx.toc = &page.toc;
        if let Some(base) = &config.theme.edit_url
            && !page.route.relative_path.is_empty()
        {
            ctx.edit_url = Some(format!(
                "{}/{}",
                base.trim_end_matches('/'),
                page.route.relative_path
            ));
        }
        ctx.markdown_url = markdown_url(config, page);
        self.renderer.render("doc.html", &ctx)
    }

    pub fn render_home(
        &self,
        page: &PageData,
        config: &SiteConfig,
        nav: &[NavItem],
    ) -> NovelResult<String> {
        let mut ctx = self.base_context(config, nav);
        ctx.page = Some(page);
        ctx.markdown_url = markdown_url(config, page);
        self.renderer.render("home.html", &ctx)
    }

    pub fn render_page_layout(
        &self,
        page: &PageData,
        config: &SiteConfig,
        nav: &[NavItem],
    ) -> NovelResult<String> {
        let mut ctx = self.base_context(config, nav);
        ctx.page = Some(page);
        ctx.markdown_url = markdown_url(config, page);
        self.renderer.render("page.html", &ctx)
    }

    pub fn render_blog(
        &self,
        page: &PageData,
        config: &SiteConfig,
        nav: &[NavItem],
    ) -> NovelResult<String> {
        let mut ctx = self.base_context(config, nav);
        ctx.page = Some(page);
        ctx.markdown_url = markdown_url(config, page);
        self.renderer.render("blog.html", &ctx)
    }

    pub fn render_404(&self, config: &SiteConfig, nav: &[NavItem]) -> NovelResult<String> {
        let ctx = self.base_context(config, nav);
        self.renderer.render("404.html", &ctx)
    }
}

fn markdown_url(config: &SiteConfig, page: &PageData) -> Option<String> {
    if !config.markdown_mirror.enabled || page.frontmatter.noindex {
        return None;
    }
    let path = if page.route.route_path == "/" {
        "/index.md".to_string()
    } else {
        let trimmed = page.route.route_path.trim_matches('/');
        if page.route.route_path.ends_with('/') {
            format!("/{trimmed}/index.md")
        } else {
            format!("/{trimmed}.md")
        }
    };

    let base = config.base.trim_end_matches('/');
    if base.is_empty() {
        Some(path)
    } else {
        Some(format!("{}{}", base, path))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    struct TestProject {
        root: PathBuf,
    }

    impl TestProject {
        fn new() -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock should be after unix epoch")
                .as_nanos();
            let root = std::env::temp_dir().join(format!(
                "novel-template-test-{}-{unique}",
                std::process::id()
            ));
            fs::create_dir_all(&root).expect("failed to create test project root");
            Self { root }
        }

        fn root(&self) -> &Path {
            &self.root
        }

        fn write_template(&self, name: &str, contents: &str) {
            let path = self.root.join("templates").join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("failed to create test template directory");
            }
            fs::write(path, contents).expect("failed to write test template");
        }
    }

    impl Drop for TestProject {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn prefers_templates_from_project_folder() {
        let project = TestProject::new();
        project.write_template("404.html", "custom 404");

        let config = SiteConfig::default();
        let engine = TemplateEngine::new(Some(project.root()), &[], &config)
            .expect("template engine should load");
        let rendered = engine
            .render_404(&config, &[])
            .expect("404 page should render");

        assert_eq!(rendered, "custom 404");
    }

    #[test]
    fn falls_back_to_embedded_templates_when_missing_from_project_folder() {
        let project = TestProject::new();
        project.write_template(
            "base.html",
            "<html><body>CUSTOM_BASE{% block content %}{% endblock %}</body></html>",
        );

        let config = SiteConfig::default();
        let engine = TemplateEngine::new(Some(project.root()), &[], &config)
            .expect("template engine should load");
        let rendered = engine
            .render_404(&config, &[])
            .expect("404 page should render");

        assert!(rendered.contains("CUSTOM_BASE"));
        assert!(rendered.contains("Page not found"));
    }

    #[cfg(any(feature = "tera", feature = "handlebars"))]
    fn home_page_with_feature(url: &str) -> crate::model::page::PageData {
        serde_json::from_value(serde_json::json!({
            "route": {
                "route_path": "/",
                "absolute_path": null,
                "relative_path": "index.md",
                "page_name": "index"
            },
            "title": "Home",
            "description": "",
            "content_html": "",
            "toc": [],
            "frontmatter": {
                "layout": "home",
                "features": [{
                    "title": "Feature",
                    "details": "Details",
                    "icon": "<img src=x onerror=alert(1)>",
                    "url": url
                }]
            }
        }))
        .expect("test page should deserialize")
    }

    #[test]
    fn built_in_engines_render_scoped_paginated_lists_and_terms() {
        assert_scoped_lists_and_terms("minijinja");
        #[cfg(feature = "tera")]
        assert_scoped_lists_and_terms("tera");
        #[cfg(feature = "handlebars")]
        assert_scoped_lists_and_terms("handlebars");
    }

    fn assert_scoped_lists_and_terms(name: &str) {
        let config = SiteConfig {
            template_engine: name.into(),
            base: "/manual/".into(),
            lang: "zh-CN".into(),
            ..SiteConfig::default()
        };
        let engine = TemplateEngine::new(None, &[], &config).unwrap();
        let entry = crate::pagination::PageRef {
            title: "Example article".into(),
            url: "/zh/posts/one".into(),
            published_at: None,
            summary_html: None,
        };
        let pages =
            crate::pagination::paginate("/zh/posts/", vec![entry.clone(), entry], 1, "page", true);
        let html = engine
            .render_list("Posts".into(), &pages[0], &config, &[])
            .unwrap();
        let html = html.replace("&#x2f;", "/").replace("&#x2F;", "/");
        assert!(html.contains("Example article"), "{name}");
        assert!(html.contains("/manual/zh/posts/one"), "{name}");
        assert!(html.contains("/manual/zh/posts/page/2/"), "{name}");
        assert!(html.contains("较早"), "{name}");
        let terms = [TermSummary {
            name: "Rust".into(),
            slug: "rust".into(),
            url: "/zh/tags/rust/".into(),
            count: 2,
        }];
        let html = engine
            .render_terms("Tags".into(), &terms, &config, &[])
            .unwrap();
        let html = html.replace("&#x2f;", "/").replace("&#x2F;", "/");
        assert!(html.contains("/manual/zh/tags/rust/"), "{name}");
        assert!(html.contains("Rust"), "{name}");
    }

    #[cfg(any(feature = "tera", feature = "handlebars"))]
    fn assert_safe_alternate_feature_card(engine_name: &str) {
        let config = SiteConfig {
            template_engine: engine_name.to_string(),
            ..SiteConfig::default()
        };
        let engine =
            TemplateEngine::new(None, &[], &config).expect("template engine should initialize");
        let page = home_page_with_feature("/guide/");
        let rendered = engine
            .render_home(&page, &config, &[])
            .expect("home page should render");

        assert!(rendered.contains(r#"<a class="feature-card" href=""#));
        assert!(!rendered.contains("window.location"));
        assert!(!rendered.contains("<img src=x"));
    }

    #[cfg(feature = "tera")]
    #[test]
    fn tera_feature_cards_do_not_inline_frontmatter_as_javascript_or_html() {
        assert_safe_alternate_feature_card("tera");
    }

    #[cfg(feature = "handlebars")]
    #[test]
    fn handlebars_feature_cards_do_not_inline_frontmatter_as_javascript_or_html() {
        assert_safe_alternate_feature_card("handlebars");
    }
}
