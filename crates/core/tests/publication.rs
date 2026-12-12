#![cfg(feature = "engine")]

use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use novel_core::plugin::{
    BuiltSiteView, ContentPlugin, OutputFiles, OutputPlugin, Plugin, PluginResult, ScopeInputs,
};
use novel_core::{DirNovel, Novel};
use serde_json::Value;

struct Marker {
    value: String,
    writes: Arc<AtomicUsize>,
}

impl Plugin for Marker {
    fn name(&self) -> &str {
        "marker"
    }
    fn on_site(&mut self, config: &mut novel_core::config::SiteConfig) -> PluginResult<()> {
        config.title.push_str(" edition");
        self.value = config
            .plugins
            .get(self.name())
            .and_then(Value::as_str)
            .unwrap_or("first")
            .to_owned();
        Ok(())
    }
    fn content(&self) -> Option<&dyn ContentPlugin> {
        Some(self)
    }
    fn output(&self) -> Option<&dyn OutputPlugin> {
        Some(self)
    }
}
impl ContentPlugin for Marker {
    fn transform_markdown(
        &self,
        markdown: String,
        _: &str,
        _: ScopeInputs<'_>,
    ) -> PluginResult<String> {
        Ok(format!("{markdown}\n\n{}", self.value))
    }
}
impl OutputPlugin for Marker {
    fn generate_files(&self, _: &BuiltSiteView) -> PluginResult<OutputFiles> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        Ok(vec![(
            "marker.txt".to_owned(),
            self.value.as_bytes().to_vec(),
        )])
    }
}

#[test]
fn repeated_builds_keep_their_plugins_and_run_output_hooks_only_on_write() {
    let project = tempfile::tempdir().unwrap();
    let docs = project.path().join("docs");
    fs::create_dir(&docs).unwrap();
    fs::write(docs.join("index.md"), "# Home").unwrap();
    let writes = Arc::new(AtomicUsize::new(0));
    let shared = writes.clone();
    let mut novel = DirNovel::new(&docs).plugin(move || Marker {
        value: String::new(),
        writes: shared.clone(),
    });
    let first = novel.build().unwrap();
    novel
        .config_mut()
        .plugins
        .insert("marker".into(), Value::from("second"));
    let second = novel.build().unwrap();
    assert_eq!(writes.load(Ordering::SeqCst), 0);
    assert_eq!(first.config().title, "Novel edition");
    assert_eq!(second.config().title, "Novel edition");
    assert!(first.page("/").unwrap().content_html.contains("first"));
    assert!(second.page("/").unwrap().content_html.contains("second"));

    let out = project.path().join("site");
    second.write_to(&out).unwrap();
    assert_eq!(
        fs::read_to_string(out.join("marker.txt")).unwrap(),
        "second"
    );
    first.write_to(&out).unwrap();
    assert_eq!(fs::read_to_string(out.join("marker.txt")).unwrap(), "first");
    assert_eq!(writes.load(Ordering::SeqCst), 2);
    for overlap in [project.path().to_owned(), docs.clone(), docs.join("site")] {
        assert!(first.write_to(overlap).is_err());
    }
    assert_eq!(fs::read_to_string(docs.join("index.md")).unwrap(), "# Home");
}

#[test]
fn failure_during_render_keeps_the_previous_site() {
    let project = tempfile::tempdir().unwrap();
    let docs = project.path().join("docs");
    fs::create_dir(&docs).unwrap();
    fs::write(docs.join("index.md"), "# Working edition").unwrap();
    let mut novel = DirNovel::new(&docs);
    let output = project.path().join("dist");
    novel.build().unwrap().write_to(&output).unwrap();
    let last = fs::read(output.join("index.html")).unwrap();
    let templates = project.path().join("templates");
    fs::create_dir(&templates).unwrap();
    fs::write(
        templates.join("doc.html"),
        "{% include 'absent-fragment.html' %}",
    )
    .unwrap();
    assert!(novel.build().unwrap().write_to(&output).is_err());
    assert_eq!(fs::read(output.join("index.html")).unwrap(), last);
    fs::remove_file(templates.join("doc.html")).unwrap();
    fs::write(docs.join("index.md"), "# New edition").unwrap();
    novel.build().unwrap().write_to(&output).unwrap();
    assert!(
        fs::read_to_string(output.join("index.html"))
            .unwrap()
            .contains("New edition")
    );
}

#[cfg(any(unix, windows))]
#[test]
fn checked_output_rejects_links_leading_outside_the_project_or_into_sources() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink as link_dir;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_dir as link_dir;
    let project = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let docs = project.path().join("docs");
    fs::create_dir_all(docs.join("guide")).unwrap();
    let link = project.path().join("linked");
    if let Err(e) = link_dir(outside.path(), &link) {
        if cfg!(windows) && e.raw_os_error() == Some(1314) {
            return;
        }
        panic!("could not create directory link: {e}");
    }
    let config = novel_core::config::SiteConfig {
        output_dir: "linked/output".to_owned(),
        ..Default::default()
    };
    assert!(novel_core::project::output_dir(&config, project.path()).is_err());
    let alias = project.path().join("alias");
    link_dir(&docs, &alias).unwrap();
    assert!(
        novel_core::project::check_output_location(
            &config,
            project.path(),
            &alias.join("uncreated/output")
        )
        .is_err()
    );
}

#[test]
fn an_unrelated_transaction_directory_is_left_intact() {
    let project = tempfile::tempdir().unwrap();
    let docs = project.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    fs::write(docs.join("index.md"), "# Site").unwrap();
    let occupied = project.path().join(".dist.novel-publish");
    fs::create_dir(&occupied).unwrap();
    fs::write(occupied.join("unrelated"), "mine").unwrap();
    let site = DirNovel::new(&docs).build().unwrap();
    assert!(site.write_to(project.path().join("dist")).is_err());
    assert_eq!(
        fs::read_to_string(occupied.join("unrelated")).unwrap(),
        "mine"
    );
}
