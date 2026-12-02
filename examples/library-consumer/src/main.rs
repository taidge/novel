//! Run with `--features engine` to build the sample site with an external plugin.
use novel_core::config::SiteConfig;

#[cfg(feature = "engine")]
mod glossary {
    use novel_core::model::page::PageData;
    use novel_core::plugin::{PageInputs, Plugin, VirtualPage};

    pub struct Glossary;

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
        let site = DirNovel::new(docs)
            .config(config)
            .plugin(glossary::Glossary)
            .build()
            .unwrap();
        let glossary = site.page("/glossary").unwrap();
        assert!(
            site.render_page(glossary)
                .unwrap()
                .contains("Source page count: 1.")
        );
    }
}
