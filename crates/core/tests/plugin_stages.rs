#![cfg(feature = "engine")]

use std::fs;
use std::sync::{Arc, Mutex};

use novel_core::config::SiteConfig;
use novel_core::error::NovelError;
use novel_core::plugin::{
    BuiltSiteView, ContentPlugin, OutputFiles, OutputPlugin, PageInputs, PageObserver, Plugin,
    PluginResult, PluginStage, ScopeInputs, VirtualPage,
};
use novel_core::{DirNovel, Novel};

struct Trace {
    calls: Arc<Mutex<Vec<String>>>,
    fail: Option<PluginStage>,
}

impl Plugin for Trace {
    fn name(&self) -> &str {
        "trace"
    }
    fn on_site(&mut self, _: &mut SiteConfig) -> PluginResult<()> {
        self.calls.lock().unwrap().push("site".into());
        Ok(())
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

impl ContentPlugin for Trace {
    fn on_scope(&self, scope: ScopeInputs<'_>, _: &SiteConfig) -> PluginResult<()> {
        self.calls.lock().unwrap().push(format!(
            "{}/{}",
            scope.version.unwrap(),
            scope.locale.unwrap()
        ));
        Ok(())
    }
    fn transform_markdown(
        &self,
        text: String,
        key: &str,
        scope: ScopeInputs<'_>,
    ) -> PluginResult<String> {
        assert_eq!(key, scope.source_key("index.md"));
        if self.fail == Some(PluginStage::Markdown) && key == "older/chinese/index.md" {
            anyhow::bail!("source rejected")
        }
        Ok(text)
    }
    fn generate_pages(&self, input: &PageInputs<'_>) -> PluginResult<Vec<VirtualPage>> {
        let route = &input.pages[0].route;
        assert_eq!(route.version.as_deref(), input.scope.version);
        assert_eq!(route.locale.as_deref(), input.scope.locale);
        if self.fail == Some(PluginStage::GeneratePages)
            && input.scope.source_prefix == "older/chinese/"
        {
            anyhow::bail!("generation failed")
        }
        Ok(vec![])
    }
}

impl PageObserver for Trace {
    fn on_page_built(&self, page: &novel_core::model::page::PageData) -> PluginResult<()> {
        if self.fail == Some(PluginStage::PageBuilt)
            && page.route.version.as_deref() == Some("v1")
            && page.route.locale.as_deref() == Some("zh")
        {
            anyhow::bail!("observer rejected")
        }
        Ok(())
    }
}

impl OutputPlugin for Trace {
    fn generate_files(&self, _: &BuiltSiteView<'_>) -> PluginResult<OutputFiles> {
        if self.fail == Some(PluginStage::Output) {
            anyhow::bail!("output rejected")
        }
        Ok(vec![])
    }
}

#[test]
fn site_runs_once_and_failures_retain_scope_source_and_stage() {
    let root = tempfile::tempdir().unwrap();
    let docs = root.path().join("docs");
    for version in ["current", "older"] {
        for locale in ["english", "chinese"] {
            let folder = docs.join(version).join(locale);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("index.md"), "# Home").unwrap();
        }
    }
    let config = SiteConfig::from_toml(
        r#"
[versions]
current="new"
[[versions.items]]
code="new"
dir="current"
[[versions.items]]
code="v1"
dir="older"
[i18n]
default_locale="en"
[[i18n.locales]]
code="en"
name="English"
dir="english"
[[i18n.locales]]
code="zh"
name="Chinese"
dir="chinese"
"#,
    )
    .unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let out = root.path().join("site");
    let run = |fail| -> anyhow::Result<()> {
        let calls = calls.clone();
        DirNovel::new(&docs)
            .config(config.clone())
            .plugin(move || Trace {
                calls: calls.clone(),
                fail,
            })
            .build()?
            .write_to(&out)
    };
    run(None).unwrap();
    let mut trace = calls.lock().unwrap().clone();
    assert_eq!(trace.remove(0), "site");
    trace.sort();
    assert_eq!(trace, ["new/en", "new/zh", "v1/en", "v1/zh"]);
    let home = out.join("index.html");
    fs::write(&home, "last good generation").unwrap();
    for failure in [
        PluginStage::Markdown,
        PluginStage::GeneratePages,
        PluginStage::PageBuilt,
        PluginStage::Output,
    ] {
        let error = run(Some(failure)).unwrap_err();
        let Some(NovelError::Plugin {
            plugin,
            stage,
            locale,
            version,
            source_key,
            source,
        }) = error.downcast_ref::<NovelError>()
        else {
            panic!("{error:?}")
        };
        assert_eq!(plugin, "trace");
        assert_eq!(*stage, failure);
        assert!(!source.to_string().is_empty());
        if failure != PluginStage::Output {
            assert_eq!(locale.as_deref(), Some("zh"));
            assert_eq!(version.as_deref(), Some("v1"));
        }
        if matches!(failure, PluginStage::Markdown | PluginStage::PageBuilt) {
            assert_eq!(source_key.as_deref(), Some("older/chinese/index.md"));
        }
        assert_eq!(fs::read_to_string(&home).unwrap(), "last good generation");
    }
}
