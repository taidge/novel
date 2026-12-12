//! Run with `--features engine` to build the sample site with an external plugin.
use novel_core::config::SiteConfig;

#[cfg(feature = "engine")]
mod glossary {
    use std::sync::{Arc, Mutex};

    use novel_core::model::page::PageData;
    use novel_core::plugin::{
        ContentPlugin, PageInputs, PageObserver, Plugin, PluginResult, VirtualPage,
    };

    #[derive(Default, Clone)]
    pub struct Glossary(pub Arc<Mutex<Vec<String>>>);

    impl Plugin for Glossary {
        fn name(&self) -> &str {
            "glossary"
        }
        fn content(&self) -> Option<&dyn ContentPlugin> {
            Some(self)
        }
        fn observer(&self) -> Option<&dyn PageObserver> {
            Some(self)
        }
    }
    impl ContentPlugin for Glossary {
        fn generate_pages(&self, input: &PageInputs<'_>) -> PluginResult<Vec<VirtualPage>> {
            let html = format!("<p>Source page count: {}.</p>", input.pages.len());
            Ok(vec![VirtualPage::new("/glossary", "Glossary", html)])
        }
    }
    impl PageObserver for Glossary {
        fn on_page_built(&self, page: &PageData) -> PluginResult<()> {
            if page.route.route_path == "/glossary" {
                assert!(page.route.absolute_path.is_none());
                self.0.lock().unwrap().push(page.route.route_path.clone());
            }
            Ok(())
        }
    }
}

fn main() {
    let config = SiteConfig::from_toml("title = 'Library guide'").unwrap();
    assert_eq!(config.title, "Library guide");

    #[cfg(feature = "engine")]
    {
        use novel_core::{DirNovel, Novel};

        let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs");
        let observer = glossary::Glossary::default();
        let record = observer.clone();
        let site = DirNovel::new(docs)
            .config(config)
            .plugin(move || record.clone())
            .build()
            .unwrap();
        assert_eq!(*observer.0.lock().unwrap(), ["/glossary"]);
        let glossary = site.page("/glossary").unwrap();
        let sources = site.pages().len() - 1;
        assert!(
            site.render_page(glossary)
                .unwrap()
                .contains(&format!("Source page count: {sources}."))
        );
    }
}
