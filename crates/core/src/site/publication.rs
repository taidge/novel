use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use tracing::info;

use super::{BuiltSite, CSS_CONTENT, JS_CONTENT, SitePage};
use crate::assets::StaticAsset;
use crate::builder::route_to_file_path;
use crate::plugin::{self, PluginStage, SiteOutput};
use crate::{build_summary, fs_retry, plugins, util};

/// The immutable destination map for one build, including reserved metadata.
/// All paths are relative to the publication directory.
#[derive(Default)]
pub struct PublicationPlan {
    files: BTreeMap<PathBuf, File>,
}

struct File {
    owner: String,
    body: Body,
}

enum Body {
    Page(usize),
    Bytes(Cow<'static, [u8]>),
    NotFound,
    Worker,
    Reserved,
}

impl PublicationPlan {
    /// Destinations in path order, paired with the source or plugin that owns them.
    pub fn files(&self) -> impl Iterator<Item = (&Path, &str)> {
        self.files
            .iter()
            .map(|(path, file)| (path.as_path(), file.owner.as_str()))
    }

    /// Resolve a physical destination, e.g. `guide/index.html`.
    pub fn owner(&self, path: impl AsRef<Path>) -> Option<&str> {
        self.files
            .get(path.as_ref())
            .map(|file| file.owner.as_str())
    }

    /// Test a site-relative path against actual file and directory index outputs.
    pub fn contains_url_path(&self, path: &str) -> bool {
        let relative = Path::new(path.trim_start_matches('/'));
        let public = |path: &Path| {
            self.files
                .get(path)
                .is_some_and(|file| !matches!(file.body, Body::Reserved))
        };
        (!path.ends_with('/') && public(relative)) || public(&relative.join("index.html"))
    }

    fn claim(
        &mut self,
        path: impl AsRef<Path>,
        owner: impl Into<String>,
        body: Body,
    ) -> Result<()> {
        let path = util::safe_join_relative(Path::new(""), path)?;
        let owner = owner.into();
        ensure!(
            !path.as_os_str().is_empty(),
            "Empty output path from {owner}"
        );
        if let Some(previous) = self.owner(&path) {
            anyhow::bail!(
                "Conflicting output {} for '{previous}' and '{owner}'",
                path.display()
            );
        }
        self.files.insert(path, File { owner, body });
        Ok(())
    }

    fn validate_directories(&self) -> Result<()> {
        // A file cannot also serve as another output's parent, in either insertion order.
        for (path, owner) in self.files() {
            for parent in path.ancestors().skip(1) {
                if let Some(other) = self.owner(parent) {
                    anyhow::bail!(
                        "Conflicting output {} for '{owner}': parent {} belongs to '{other}'",
                        path.display(),
                        parent.display()
                    );
                }
            }
        }
        Ok(())
    }
}

impl BuiltSite {
    /// Inspect the same validated destinations used by check and publication.
    pub fn publication_plan(&self) -> &PublicationPlan {
        &self.plan
    }

    pub(super) fn plan_outputs(&self, assets: Vec<StaticAsset>) -> Result<PublicationPlan> {
        let mut plan = PublicationPlan::default();
        for (index, page) in self.routes().enumerate() {
            let owner = match page {
                SitePage::Content(p) if !p.route.relative_path.is_empty() => {
                    p.route.relative_path.as_str()
                }
                _ => page.title(),
            };
            plan.claim(
                route_to_file_path(Path::new(""), page.route_path())?,
                owner,
                Body::Page(index),
            )?;
        }
        for asset in assets {
            plan.claim(
                asset.route,
                asset.file_path,
                Body::Bytes(Cow::Owned(asset.data)),
            )?;
        }
        let (css, js) = self.engine.asset_names();
        for (name, owner, data) in [
            (css, "built-in stylesheet", CSS_CONTENT),
            (js, "built-in JavaScript", JS_CONTENT),
        ] {
            plan.claim(
                Path::new("assets").join(name),
                owner,
                Body::Bytes(Cow::Borrowed(data.as_bytes())),
            )?;
        }
        plan.claim("404.html", "404 page", Body::NotFound)?;
        plan.claim(build_summary::META_FILE, "build summary", Body::Reserved)?;
        plan.claim(
            fs_retry::OUTPUT_MARKER,
            "publication marker",
            Body::Reserved,
        )?;
        if self.engine.has_manifest(&self.config) {
            plan.claim("service-worker.js", "PWA worker", Body::Worker)?;
        }
        if let Some(html) = self.locale_redirect()? {
            plan.claim(
                "index.html",
                "locale redirect",
                Body::Bytes(Cow::Owned(html.into_bytes())),
            )?;
        }
        let view = self.as_view();
        let mut redirects = HashSet::new();
        if self.has_redirects {
            for route in self.config.redirects.keys().chain(
                self.pages
                    .iter()
                    .filter(|p| p.frontmatter.redirect.is_some())
                    .map(|p| &p.route.route_path),
            ) {
                redirects.insert(route_to_file_path(Path::new(""), route)?);
            }
        }
        for plugin in &self.plugins {
            for (path, bytes) in plugin::output_files(plugin.as_ref(), &view)? {
                let path = util::safe_join_relative(Path::new(""), path)?;
                // Only explicit redirects may displace a page. Aliases, assets and
                // multiple producers for the same redirect remain conflicts.
                if plugin.outputs().contains(&SiteOutput::Redirects)
                    && redirects.remove(&path)
                    && plan
                        .files
                        .get(&path)
                        .is_some_and(|f| matches!(f.body, Body::Page(_)))
                {
                    plan.files.remove(&path);
                }
                plan.claim(path, plugin.name(), Body::Bytes(Cow::Owned(bytes)))?;
            }
        }
        ensure!(
            redirects.is_empty(),
            "Missing redirect outputs: {redirects:?}"
        );
        plan.validate_directories()?;
        for plugin in &self.plugins {
            if let Some(output) = plugin.output() {
                plugin::invoke(
                    plugin.as_ref(),
                    PluginStage::Manifest,
                    None,
                    None,
                    output.validate_manifest(&plan),
                )?;
            }
        }
        Ok(plan)
    }

    pub(super) fn write_generation(
        &self,
        dir: &Path,
        previous: Option<&build_summary::BuildSummary>,
    ) -> Result<()> {
        let pages: Vec<_> = self.routes().collect();
        let mut worker = None;
        for (path, file) in &self.plan.files {
            let dest = dir.join(path);
            let data: Cow<'_, [u8]> = match &file.body {
                Body::Reserved => continue,
                Body::Worker => {
                    worker = Some(dest);
                    continue;
                }
                Body::Page(i) => Cow::Owned(self.render_page(pages[*i])?.into_bytes()),
                Body::NotFound => Cow::Owned(self.render_404()?.into_bytes()),
                Body::Bytes(data) => Cow::Borrowed(data.as_ref()),
            };
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            util::write_output(&dest, data, &file.owner)?;
        }
        // The worker revision depends on the final bytes of all public files.
        if let Some(dest) = worker {
            let script = plugins::pwa::generate_service_worker(&self.as_view(), dir)?;
            util::write_output(&dest, script, "PWA worker")?;
        }
        let summary = build_summary::BuildSummary::collect(dir);
        for line in summary.render(previous).lines() {
            info!("{line}");
        }
        if let Err(e) = summary.write(dir) {
            tracing::debug!("Could not write .novel-build.json: {e}");
        }
        Ok(())
    }
}
