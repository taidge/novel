#![cfg(feature = "engine")]

use std::fs;
use std::sync::Mutex;

use novel_core::model::page::PageData;
use novel_core::plugin::{
    BuiltSiteView, ContentPlugin, OutputFiles, OutputPlugin, PageObserver, Plugin, PluginResult,
    ScopeInputs,
};
use novel_core::{DirNovel, Novel};

#[derive(Default)]
struct LastTitle(Mutex<String>);

impl Plugin for LastTitle {
    fn name(&self) -> &str {
        "last-title"
    }
    fn content(&self) -> Option<&dyn ContentPlugin> {
        Some(self)
    }
    fn observer(&self) -> Option<&dyn PageObserver> {
        Some(self)
    }
    fn output(&self) -> Option<&dyn OutputPlugin> {
        Some(self)
    }
}
impl ContentPlugin for LastTitle {
    fn transform_markdown(
        &self,
        markdown: String,
        _: &str,
        _: ScopeInputs<'_>,
    ) -> PluginResult<String> {
        Ok(format!("{markdown}\n\nTransformed body"))
    }
}
impl PageObserver for LastTitle {
    fn on_page_built(&self, page: &PageData) -> PluginResult<()> {
        *self.0.lock().unwrap() = page.title.clone();
        Ok(())
    }
}
impl OutputPlugin for LastTitle {
    fn generate_files(&self, _: &BuiltSiteView<'_>) -> PluginResult<OutputFiles> {
        Ok(vec![(
            "title.txt".into(),
            self.0.lock().unwrap().as_bytes().to_vec(),
        )])
    }
}

#[test]
fn interleaved_builds_keep_original_inputs_and_plugin_instances() {
    let root = tempfile::tempdir().unwrap();
    let docs = root.path().join("docs");
    fs::create_dir(&docs).unwrap();
    let mut builder = DirNovel::new(&docs)
        .with_theme(|theme| theme.custom_css = Some("style.css".into()))
        .with_standard_plugins()
        .plugin(LastTitle::default);
    let mut build = |name: &str| {
        fs::write(docs.join("index.md"), format!("# {name}")).unwrap();
        fs::write(docs.join("asset.txt"), name).unwrap();
        fs::write(root.path().join("style.css"), format!("/* {name} */")).unwrap();
        builder.build().unwrap()
    };
    let first = build("First");
    let second = build("Second");
    fs::remove_file(docs.join("index.md")).unwrap();
    fs::remove_file(docs.join("asset.txt")).unwrap();
    fs::remove_file(root.path().join("style.css")).unwrap();
    assert!(builder.build().is_err());

    let publish = |site: &novel_core::BuiltSite, title: &str| {
        let out = root.path().join(title);
        site.write_to(&out).unwrap();
        let read = |name: &str| fs::read_to_string(out.join(name)).unwrap();
        assert!(read("index.html").contains(&format!("/* {title} */")));
        assert!(read("index.html").contains("Transformed body"));
        assert_eq!(read("index.md"), format!("# {title}"));
        assert!(read("llms-full.txt").contains(&format!("# {title}")));
        assert!(!read("llms-full.txt").contains("Transformed body"));
        assert_eq!(read("title.txt"), title);
        assert_eq!(read("asset.txt"), title);
        let page = site.page("/").unwrap();
        assert!(
            !serde_json::to_value(page)
                .unwrap()
                .as_object()
                .unwrap()
                .contains_key("markdown_source")
        );
    };
    std::thread::scope(|threads| {
        threads.spawn(|| publish(&first, "First"));
        threads.spawn(|| publish(&second, "Second"));
    });
    publish(&first, "First");
}

#[cfg(feature = "sass")]
#[test]
fn compiled_stylesheet_is_part_of_the_original_build() {
    let root = tempfile::tempdir().unwrap();
    let docs = root.path().join("docs");
    fs::create_dir(&docs).unwrap();
    fs::write(docs.join("index.md"), "# Styles").unwrap();
    let source = root.path().join("app.scss");
    fs::write(&source, "body { color: red; }").unwrap();
    let mut builder = DirNovel::new(&docs);
    builder
        .config_mut()
        .sass
        .entries
        .push(vec!["app.scss".into(), "assets/app.css".into()]);
    let site = builder.build().unwrap();
    fs::remove_file(&source).unwrap();
    let out = root.path().join("dist");
    site.write_to(&out).unwrap();
    assert!(
        fs::read_to_string(out.join("assets/app.css"))
            .unwrap()
            .contains("red")
    );
}
