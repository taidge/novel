mod page;
use std::collections::HashMap;
use std::path::Path;

pub use page::{PageInputs, ParsedPage, VirtualPage};

use crate::config::SiteConfig;
use crate::model::navigation::{NavItem, SidebarItem};
use crate::model::page::PageData;

type PluginFactory = Box<dyn Fn() -> Box<dyn Plugin> + Send + Sync>;

/// Builders hold recipes. A built site owns the plugin instances for its entire lifetime.
#[derive(Default)]
pub(crate) struct PluginRegistry {
    factories: Vec<PluginFactory>,
}

impl PluginRegistry {
    pub fn register<P: Plugin + 'static>(&mut self, make: impl Fn() -> P + Send + Sync + 'static) {
        self.factories.push(Box::new(move || Box::new(make())));
    }

    pub fn prepare_build(&self, config: &mut SiteConfig) -> Vec<Box<dyn Plugin>> {
        let mut plugins: Vec<_> = self.factories.iter().map(|make| make()).collect();
        for plugin in &plugins {
            plugin.on_config(config);
        }
        for plugin in &mut plugins {
            plugin.configure(config.plugins.get(plugin.name()));
        }
        plugins
    }
}

/// Visible pages and configuration for a single scope, before URL prefixing.
pub struct NavigationInputs<'a> {
    pub pages: &'a [PageData],
    pub config: &'a SiteConfig,
    pub project_root: Option<&'a Path>,
}

/// Edit both trees in place. Hooks run in registration order and see earlier edits.
pub trait NavigationHook: Send + Sync {
    fn transform(
        &self,
        input: &NavigationInputs<'_>,
        nav: &mut Vec<NavItem>,
        sidebar: &mut HashMap<String, Vec<SidebarItem>>,
    ) -> anyhow::Result<()>;
}

/// Borrowed site data for output hooks.
pub struct BuiltSiteView<'a> {
    pub has_redirects: bool,
    pub config: &'a SiteConfig,
    pub pages: &'a [PageData],
    pub nav: &'a [NavItem],
    pub sidebar: &'a HashMap<String, Vec<SidebarItem>>,
    pub project_root: Option<&'a Path>,
}

/// Outputs that the built-in theme and publication steps can reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteOutput {
    Search,
    Markdown,
    Manifest,
    Feed,
    Sitemap,
    Redirects,
}

impl BuiltSiteView<'_> {
    /// Content that still owns its public route after explicit redirects.
    /// Alias routes remain additional entry points to the same content.
    pub fn content_pages(&self) -> impl Iterator<Item = &PageData> {
        let redirected: std::collections::HashSet<_> = self
            .config
            .redirects
            .keys()
            .map(|path| path.trim_matches('/'))
            .collect();
        self.pages.iter().filter(move |page| {
            !self.has_redirects
                || (page.frontmatter.redirect.is_none()
                    && !redirected.contains(page.route.route_path.trim_matches('/')))
        })
    }
}

/// Extension point for Novel's build pipeline.
///
/// Implement this trait to hook into configuration, markdown/HTML transforms,
/// post-build file generation, and template helper registration.
pub trait Plugin: Send + Sync {
    /// Human-readable name (used in error messages, logging, etc.).
    fn name(&self) -> &str;

    /// Declare optional site features supplied by this plugin.
    fn outputs(&self) -> &'static [SiteOutput] {
        &[]
    }

    /// Called before the build starts — mutate the site config if needed.
    fn on_config(&self, _config: &mut SiteConfig) {}

    /// Configure the plugin from the `[plugins.<name>]` section in config.
    fn configure(&mut self, _value: Option<&serde_json::Value>) {}

    /// Called before any pages are processed.
    fn on_pre_build(&self, _config: &SiteConfig) {}

    /// Transform raw markdown before it is parsed.
    fn transform_markdown(&self, markdown: String, _path: &Path) -> String {
        markdown
    }

    /// Replace the body HTML of a parsed source page. Each plugin sees previous replacements.
    /// Returning `None` keeps the current body. Markdown and Typst both use this hook.
    fn transform_html(&self, _page: &ParsedPage) -> Option<String> {
        None
    }

    /// Observe each published content page, including virtual pages, once after site validation.
    /// Navigation, translations and version links have been resolved at this point.
    fn on_page_built(&self, _page: &PageData) {}

    /// Return `Some(self)` to opt into scope-local navigation edits.
    fn navigation(&self) -> Option<&dyn NavigationHook> {
        None
    }

    /// Supply extra content pages for the current scope before navigation is derived.
    /// All plugins see the same visible source pages. Virtual pages follow publication rules.
    fn generate_pages(&self, _input: &PageInputs) -> Vec<VirtualPage> {
        vec![]
    }

    /// Generate additional output files after the build completes.
    ///
    /// Returns a list of `(relative_path, contents)` pairs that will be
    /// written into the output directory.
    fn on_build_complete(&self, _site: &BuiltSiteView) -> Vec<(String, Vec<u8>)> {
        vec![]
    }

    /// Register helpers on the built-in MiniJinja renderer during initialization.
    /// Other renderers configure their own template backends.
    fn register_template_helpers(&self, _env: &mut minijinja::Environment<'static>) {}

    /// Return custom container directives provided by this plugin.
    fn container_directives(&self) -> Vec<Box<dyn ContainerDirective>> {
        vec![]
    }
}

/// A custom container directive that plugins can provide.
///
/// Container directives are triggered by `::: name` blocks in markdown:
///
/// ```text
/// ::: my-directive Title
/// body content
/// :::
/// ```
pub trait ContainerDirective: Send + Sync {
    /// The keyword after `:::` that triggers this directive.
    fn name(&self) -> &str;

    /// Render the directive into HTML.
    fn render(&self, title: &str, body: &str) -> String;
}
