mod page;
use std::collections::HashMap;
use std::path::Path;

pub use anyhow::Result as PluginResult;
pub use page::{PageInputs, ParsedPage, VirtualPage};

use crate::config::SiteConfig;
use crate::error::{NovelError, NovelResult};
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

    pub fn prepare_build(&self, config: &mut SiteConfig) -> NovelResult<Vec<Box<dyn Plugin>>> {
        let mut plugins: Vec<_> = self.factories.iter().map(|make| make()).collect();
        for plugin in &mut plugins {
            let result = plugin.on_site(config);
            invoke(plugin.as_ref(), PluginStage::Site, None, None, result)?;
        }
        Ok(plugins)
    }
}

/// Identifies one scope for both storage adapters. Keys use slash separators.
#[derive(Clone, Copy, Debug)]
pub struct ScopeInputs<'a> {
    pub locale: Option<&'a str>,
    pub version: Option<&'a str>,
    pub source_prefix: &'a str,
}

impl ScopeInputs<'_> {
    /// Resolve a scope-relative source path into its full input key.
    pub fn source_key(&self, relative: &str) -> String {
        format!("{}{relative}", self.source_prefix)
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum PluginStage {
    Site,
    Scope,
    Markdown,
    Html,
    GeneratePages,
    Navigation,
    Template,
    PageBuilt,
    Output,
    Manifest,
}

pub(crate) fn invoke<T>(
    plugin: &dyn Plugin,
    stage: PluginStage,
    scope: Option<&ScopeInputs<'_>>,
    source_key: Option<&str>,
    result: anyhow::Result<T>,
) -> NovelResult<T> {
    result.map_err(|source| NovelError::Plugin {
        plugin: plugin.name().into(),
        stage,
        version: scope.and_then(|s| s.version).map(str::to_owned),
        locale: scope.and_then(|s| s.locale).map(str::to_owned),
        source_key: source_key.map(str::to_owned),
        source,
    })
}

/// Visible pages and configuration for a single scope, before URL prefixing.
pub struct NavigationInputs<'a> {
    pub scope: ScopeInputs<'a>,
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

/// A plugin is constructed once per site. Opt into stages by returning
/// the corresponding implementation, usually Some(self).
pub trait Plugin: Send + Sync {
    fn name(&self) -> &str;
    fn outputs(&self) -> &'static [SiteOutput] {
        &[]
    }

    /// Runs once before scopes are derived. Read settings from config.plugins.
    fn on_site(&mut self, _config: &mut SiteConfig) -> anyhow::Result<()> {
        Ok(())
    }
    fn content(&self) -> Option<&dyn ContentPlugin> {
        None
    }
    fn navigation(&self) -> Option<&dyn NavigationHook> {
        None
    }
    fn observer(&self) -> Option<&dyn PageObserver> {
        None
    }
    fn output(&self) -> Option<&dyn OutputPlugin> {
        None
    }
    fn template(&self) -> Option<&dyn crate::template::MiniJinjaHook> {
        None
    }
}

/// Scope-local content processing. Source transforms may run concurrently.
pub trait ContentPlugin: Send + Sync {
    fn on_scope(&self, _scope: ScopeInputs<'_>, _config: &SiteConfig) -> anyhow::Result<()> {
        Ok(())
    }
    fn transform_markdown(
        &self,
        markdown: String,
        _source_key: &str,
        _scope: ScopeInputs<'_>,
    ) -> anyhow::Result<String> {
        Ok(markdown)
    }
    fn transform_html(
        &self,
        _page: &ParsedPage,
        _scope: ScopeInputs<'_>,
    ) -> anyhow::Result<Option<String>> {
        Ok(None)
    }
    fn generate_pages(&self, _input: &PageInputs<'_>) -> anyhow::Result<Vec<VirtualPage>> {
        Ok(vec![])
    }
    fn container_directives(&self) -> Vec<Box<dyn ContainerDirective>> {
        vec![]
    }
}

/// Observes validation of a page, before publication.
pub trait PageObserver: Send + Sync {
    fn on_page_built(&self, page: &PageData) -> anyhow::Result<()>;
}

pub type OutputFiles = Vec<(String, Vec<u8>)>;

/// Provide relative output paths and bytes. Return an empty collection to skip output.
pub trait OutputPlugin: Send + Sync {
    /// Check all final owners before any template is rendered.
    fn validate_manifest(&self, _plan: &crate::PublicationPlan) -> anyhow::Result<()> {
        Ok(())
    }

    /// Infallible notification after the generation has been installed.
    /// Never called by `check_output` or when a generation fails.
    fn on_published(&self, _plan: &crate::PublicationPlan, _dir: &Path) {}

    /// Produce bytes once per build, before page observers run.
    fn generate_files(&self, site: &BuiltSiteView<'_>) -> anyhow::Result<OutputFiles>;
}

pub(crate) fn output_files(
    plugin: &dyn Plugin,
    view: &BuiltSiteView<'_>,
) -> NovelResult<OutputFiles> {
    let Some(output) = plugin.output() else {
        return Ok(Vec::new());
    };
    invoke(
        plugin,
        PluginStage::Output,
        None,
        None,
        output.generate_files(view),
    )
}

pub(crate) fn notify_page(
    plugin: &dyn Plugin,
    page: &PageData,
    scopes: &[crate::scope::RenderScope],
) -> NovelResult<()> {
    let Some(observer) = plugin.observer() else {
        return Ok(());
    };
    let Err(error) = observer.on_page_built(page) else {
        return Ok(());
    };
    let route = &page.route;
    let key = (!route.relative_path.is_empty()).then(|| {
        scopes
            .iter()
            .find(|s| crate::scope::matches_route_prefix(&route.route_path, &s.prefix))
            .map(|s| {
                s.source_dir
                    .join(&route.relative_path)
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/")
            })
            .unwrap_or_else(|| route.relative_path.clone())
    });
    let scope = ScopeInputs {
        locale: route.locale.as_deref(),
        version: route.version.as_deref(),
        source_prefix: "",
    };
    invoke(
        plugin,
        PluginStage::PageBuilt,
        Some(&scope),
        key.as_deref(),
        Err(error),
    )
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
