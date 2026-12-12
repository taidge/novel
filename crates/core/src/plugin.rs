mod page;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

pub use page::{PageInputs, ParsedPage, VirtualPage};

use crate::config::SiteConfig;
use crate::model::navigation::{NavItem, SidebarItem};
use crate::model::page::PageData;

#[derive(Clone, Default)]
pub(crate) struct PluginRegistry(Arc<Mutex<PluginSet>>);

#[derive(Default)]
pub(crate) struct PluginSet {
    pub items: Vec<Box<dyn Plugin>>,
    configuration: Vec<Option<serde_json::Value>>,
}

impl PluginRegistry {
    pub fn lock(&self) -> MutexGuard<'_, PluginSet> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }
}

impl PluginSet {
    pub fn prepare_build(&mut self, config: &mut SiteConfig) {
        for plugin in &self.items {
            plugin.on_config(config);
        }
        self.configuration.clear();
        for plugin in &mut self.items {
            let value = config.plugins.get(plugin.name());
            plugin.configure(value);
            self.configuration.push(value.cloned());
        }
    }

    /// Reapply a site's captured configuration if another build has since used this registry.
    pub fn for_output(&mut self, config: &SiteConfig, count: usize) -> &[Box<dyn Plugin>] {
        for (plugin, previous) in self.items[..count].iter_mut().zip(&mut self.configuration) {
            let value = config.plugins.get(plugin.name());
            if value != previous.as_ref() {
                plugin.configure(value);
                *previous = value.cloned();
            }
        }
        &self.items[..count]
    }
}

/// Borrowed site data for navigation and output hooks. Navigation hooks run per scope.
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

    /// Transform the navigation items after they are generated.
    fn transform_nav(&self, nav: Vec<NavItem>, _site: &BuiltSiteView) -> Vec<NavItem> {
        nav
    }

    /// Transform the sidebar after it is generated.
    fn transform_sidebar(
        &self,
        sidebar: HashMap<String, Vec<SidebarItem>>,
        _site: &BuiltSiteView,
    ) -> HashMap<String, Vec<SidebarItem>> {
        sidebar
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
