use std::path::Path;

use anyhow::{Context, Result};
use salvo::prelude::*;
use salvo::serve_static::StaticDir;

use crate::BuiltSite;

struct TemporarySite {
    files: StaticDir,
    // Keep both the published files and their sibling transaction directory
    // alive until the last reference to this handler is dropped.
    _root: tempfile::TempDir,
}

#[handler]
impl TemporarySite {
    async fn handle(
        &self,
        req: &mut Request,
        depot: &mut Depot,
        res: &mut Response,
        ctrl: &mut FlowCtrl,
    ) {
        self.files.handle(req, depot, res, ctrl).await;
    }
}

impl BuiltSite {
    /// Convert this built site into a Salvo router that serves the documentation.
    ///
    /// The site is first written to a temporary directory, then served as
    /// static files. This is suitable for embedding docs in a Salvo web app:
    ///
    /// ```ignore
    /// let docs = EmbedNovel::<Docs>::new().title("API Docs").build()?;
    /// let router = Router::new().push(
    ///     Router::with_path("docs").push(docs.into_salvo_router()?)
    /// );
    /// ```
    pub fn into_salvo_router(self) -> Result<Router> {
        self.temporary_router(tempfile::tempdir()?)
    }

    fn temporary_router(self, root: tempfile::TempDir) -> Result<Router> {
        let output = root.path().join("site");
        self.write_to(&output)
            .with_context(|| format!("failed to prepare Salvo site in {}", output.display()))?;
        Ok(Router::with_path("{**path}").get(TemporarySite {
            files: static_files(&output),
            _root: root,
        }))
    }
}

/// Create a Salvo router that serves static files from a directory.
pub fn salvo_static_router(dir: impl AsRef<Path>) -> Result<Router> {
    Ok(Router::with_path("{**path}").get(static_files(dir.as_ref())))
}

/// Serve directory indexes using the same settings as the local CLI.
pub fn static_files(dir: &Path) -> StaticDir {
    StaticDir::new(dir.to_path_buf())
        .defaults("index.html")
        .auto_list(false)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::{DirNovel, Novel};

    #[test]
    fn last_router_reference_releases_site_and_publication_state() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().to_owned();
        let docs =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/custom_renderer");
        let site = DirNovel::new(docs).build().unwrap();
        let router = Arc::new(site.temporary_router(root).unwrap());
        let active = router.clone();
        drop(router);
        assert!(path.join("site/index.html").is_file());
        assert!(path.join(".site.novel-publish").is_dir());
        drop(active);
        assert!(!path.exists());
    }
}
