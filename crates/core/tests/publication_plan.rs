#![cfg(feature = "engine")]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use novel_core::plugin::{BuiltSiteView, OutputFiles, OutputPlugin, Plugin, PluginResult};
use novel_core::{DirNovel, Novel, PublicationPlan};

struct Export {
    path: &'static str,
    published: Arc<AtomicUsize>,
}

impl Plugin for Export {
    fn name(&self) -> &str {
        "export"
    }
    fn output(&self) -> Option<&dyn OutputPlugin> {
        Some(self)
    }
}

impl OutputPlugin for Export {
    fn generate_files(&self, _: &BuiltSiteView<'_>) -> PluginResult<OutputFiles> {
        Ok(vec![(self.path.into(), b"exported".to_vec())])
    }

    fn validate_manifest(&self, plan: &PublicationPlan) -> PluginResult<()> {
        assert_eq!(plan.owner(self.path), Some("export"));
        assert_eq!(plan.owner("assets/main.js"), Some("built-in JavaScript"));
        assert_eq!(plan.owner("index.html"), Some("index.md"));
        if plan.owner("a.txt").is_none() {
            return Err(std::io::Error::other("missing dependency").into());
        }
        assert_eq!(plan.owner("a.txt"), Some("a.txt"));
        assert!(plan.contains_url_path("/"));
        assert!(!plan.contains_url_path("/.novel-output"));
        Ok(())
    }

    fn on_published(&self, plan: &PublicationPlan, dir: &Path) {
        assert_eq!(plan.owner(self.path), Some("export"));
        assert_eq!(fs::read(dir.join(self.path)).unwrap(), b"exported");
        self.published.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn conflicts_report_both_owners_before_rendering_or_publication() {
    let root = tempfile::tempdir().unwrap();
    let docs = root.path().join("docs");
    fs::create_dir(&docs).unwrap();
    fs::write(docs.join("index.md"), "# Test").unwrap();
    let published = Arc::new(AtomicUsize::new(0));
    for (path, owner) in [
        ("assets/main.js", "built-in JavaScript"),
        ("assets", "built-in"),
        ("404.html", "404 page"),
        (".novel-output", "publication marker"),
        (".novel-build.json", "build summary"),
        ("index.html", "index.md"),
    ] {
        let count = published.clone();
        let error = DirNovel::new(&docs)
            .plugin(move || Export {
                path,
                published: count.clone(),
            })
            .build()
            .err()
            .unwrap()
            .to_string();
        assert!(
            error.contains("Conflicting output")
                && error.contains("export")
                && error.contains(owner),
            "{error}"
        );
    }
    assert_eq!(published.load(Ordering::SeqCst), 0);
    assert!(!root.path().join("dist").exists());
}

#[test]
fn checking_and_failed_writes_do_not_signal_publication() {
    let root = tempfile::tempdir().unwrap();
    let docs = root.path().join("docs");
    fs::create_dir(&docs).unwrap();
    fs::write(docs.join("index.md"), "[Export](/data/file.txt)").unwrap();

    let published = Arc::new(AtomicUsize::new(0));
    let count = published.clone();
    let mut builder = DirNovel::new(&docs).plugin(move || Export {
        path: "data/file.txt",
        published: count.clone(),
    });
    builder.config_mut().markdown.check_dead_links = true;
    let error = builder.build().err().unwrap();
    assert!(
        matches!(error.downcast_ref::<novel_core::error::NovelError>(),
        Some(novel_core::error::NovelError::Plugin {
            stage: novel_core::plugin::PluginStage::Manifest, plugin, ..
        }) if plugin=="export")
    );
    fs::write(docs.join("a.txt"), "a").unwrap();
    let site = builder.build().unwrap();
    site.check_output().unwrap();
    assert!(site.write_to(&docs).is_err());
    assert_eq!(published.load(Ordering::SeqCst), 0);
    let dir = root.path().join("dist");
    site.write_to(&dir).unwrap();
    assert_eq!(published.load(Ordering::SeqCst), 1);
    for (path, _) in site.publication_plan().files() {
        assert!(dir.join(path).is_file(), "{}", path.display());
    }
}
