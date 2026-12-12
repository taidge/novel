#![cfg(feature = "engine")]

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use novel_core::model::navigation::SidebarItem;
use novel_core::model::page::PageData;
use novel_core::plugin::{
    ContentPlugin, PageInputs, PageObserver, ParsedPage, Plugin, PluginResult, ScopeInputs,
    VirtualPage,
};
use novel_core::{DirNovel, Novel};

#[derive(Default, Clone)]
struct RecordPages {
    built: Arc<Mutex<Vec<PageData>>>,
}

impl Plugin for RecordPages {
    fn name(&self) -> &str {
        "record-pages"
    }
    fn content(&self) -> Option<&dyn ContentPlugin> {
        Some(self)
    }
    fn observer(&self) -> Option<&dyn PageObserver> {
        Some(self)
    }
}
impl ContentPlugin for RecordPages {
    fn transform_html(
        &self,
        page: &ParsedPage,
        _: ScopeInputs<'_>,
    ) -> PluginResult<Option<String>> {
        Ok((page.route.route_path == "/guide/one")
            .then(|| format!("{}<p>Transformed source</p>", page.content_html)))
    }
    fn generate_pages(&self, input: &PageInputs<'_>) -> PluginResult<Vec<VirtualPage>> {
        assert_eq!(input.pages.len(), 2);
        let source = input
            .pages
            .iter()
            .find(|p| p.route.route_path == "/guide/one")
            .unwrap();
        assert!(source.content_html.contains("Transformed source"));
        let mut page = VirtualPage::new("/guide/two", "Generated guide", "<p>Final body</p>");
        page.summary_html = Some("<p>Generated summary</p>".into());
        let mut draft = VirtualPage::new("/guide/draft", "Virtual draft", "");
        draft.frontmatter.draft = true;
        let hidden = VirtualPage::new("/private/hidden", "Hidden collection page", "");
        Ok(vec![page, draft, hidden])
    }
}
impl PageObserver for RecordPages {
    fn on_page_built(&self, page: &PageData) -> PluginResult<()> {
        self.built.lock().unwrap().push(page.clone());
        Ok(())
    }
}

fn write(root: &Path, relative: &str, contents: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

#[test]
fn source_and_virtual_pages_complete_the_same_scoped_build() {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "novel.toml",
        r#"
[theme]
edit_url = "https://edit.invalid/content/"
[i18n]
default_locale = "en"
[[i18n.locales]]
code = "en"
name = "English"
dir = "english"
[[i18n.locales]]
code = "zh"
name = "中文"
dir = "chinese"
"#,
    );
    for scope in ["english", "chinese"] {
        let docs = root.path().join("docs").join(scope);
        write(&docs, "index.md", "# Home");
        write(&docs, "guide/one.md", "# One");
        write(
            &docs,
            "guide/source-draft.md",
            "---\ndraft: true\n---\n# Draft",
        );
        write(
            &docs,
            "guide/_collection.toml",
            "layout = 'doc'\nper_page = 1",
        );
        write(&docs, "private/_collection.toml", "publish = false");
    }

    let recorder = RecordPages::default();
    let site = DirNovel::load(root.path())
        .unwrap()
        .plugin({
            let recorder = recorder.clone();
            move || recorder.clone()
        })
        .build()
        .unwrap();
    let observed = recorder.built.lock().unwrap();
    assert_eq!(observed.len(), 6);
    assert_eq!(observed.len(), site.pages().len());
    for code in ["en", "zh"] {
        let source_url = format!("/{code}/guide/one");
        let generated_url = format!("/{code}/guide/two");
        let source = observed
            .iter()
            .find(|p| p.route.route_path == source_url)
            .unwrap();
        let generated = observed
            .iter()
            .find(|p| p.route.route_path == generated_url)
            .unwrap();
        assert_eq!(source.translations.len(), 2);
        assert!(source.content_html.contains("Transformed source"));
        assert_eq!(source.next_page.as_ref().unwrap().url, generated_url);
        assert_eq!(generated.prev_page.as_ref().unwrap().url, source_url);
        assert_eq!(generated.breadcrumbs.last().unwrap().url, generated_url);
        assert_eq!(generated.route.locale.as_deref(), Some(code));
        assert_eq!(generated.route.absolute_path, None);
        assert!(generated.route.relative_path.is_empty());
        assert_eq!(generated.word_count, Some(2));
        assert_eq!(generated.collection, Some(format!("{code}/guide")));
        assert_eq!(
            generated.summary_html.as_deref(),
            Some("<p>Generated summary</p>")
        );
        assert!(generated.translations.is_empty());
        let sidebar = &site.sidebar()[&format!("/{code}/guide")];
        assert!(
            sidebar
                .iter()
                .any(|i| matches!(i, SidebarItem::Link { url, .. } if url == &generated_url))
        );
        assert!(
            site.generated_route_paths()
                .any(|p| p == format!("/{code}/guide/page/2/"))
        );
        assert!(site.render_page(source).unwrap().contains("edit.invalid"));
        assert!(
            !site
                .render_page(generated)
                .unwrap()
                .contains("edit.invalid")
        );
    }
}

struct ConflictingPage(Arc<Mutex<Vec<String>>>);

impl Plugin for ConflictingPage {
    fn name(&self) -> &str {
        "conflicting-page"
    }
    fn content(&self) -> Option<&dyn ContentPlugin> {
        Some(self)
    }
    fn observer(&self) -> Option<&dyn PageObserver> {
        Some(self)
    }
}
impl ContentPlugin for ConflictingPage {
    fn generate_pages(&self, _: &PageInputs<'_>) -> PluginResult<Vec<VirtualPage>> {
        Ok(vec![VirtualPage::new("/guide", "Generated guide", "")])
    }
}
impl PageObserver for ConflictingPage {
    fn on_page_built(&self, page: &PageData) -> PluginResult<()> {
        self.0.lock().unwrap().push(page.title.clone());
        Ok(())
    }
}

#[test]
fn conflicting_virtual_page_fails_before_built_callbacks() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "docs/guide/index.md", "# Existing guide");
    let observed = Arc::new(Mutex::new(Vec::new()));
    let err = DirNovel::load(root.path())
        .unwrap()
        .plugin({
            let observed = observed.clone();
            move || ConflictingPage(observed.clone())
        })
        .build()
        .err()
        .unwrap();
    assert!(err.to_string().contains("Conflicting output"));
    assert!(observed.lock().unwrap().is_empty());
}
