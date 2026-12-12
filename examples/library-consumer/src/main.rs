//! Run with `--features engine` to build the sample site with an external plugin.
use novel_core::config::SiteConfig;

#[cfg(feature = "engine")]
mod glossary {
    use std::sync::{Arc, Mutex};

    use novel_core::model::page::PageData;
    use novel_core::plugin::{PageInputs, Plugin, VirtualPage};

    #[derive(Default, Clone)]
    pub struct Glossary(pub Arc<Mutex<Vec<String>>>);

    impl Plugin for Glossary {
        fn name(&self) -> &str {
            "glossary"
        }

        fn generate_pages(&self, input: &PageInputs<'_>) -> Vec<VirtualPage> {
            let html = format!("<p>Source page count: {}.</p>", input.pages.len());
            vec![VirtualPage::new("/glossary", "Glossary", html)]
        }

        fn on_page_built(&self, page: &PageData) {
            if page.route.route_path == "/glossary" {
                assert!(page.route.absolute_path.is_none());
                self.0.lock().unwrap().push(page.route.route_path.clone());
            }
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
