use novel_core::config::SiteConfig;
#[cfg(feature = "engine")]
mod plugin {
    use novel_core::plugin::Plugin;
    use novel_core::types::PageData;

    use super::SiteConfig;
    pub struct Example;
    impl Plugin for Example {
        fn name(&self) -> &str {
            "probe"
        }
        fn on_config(&self, cfg: &mut SiteConfig) {
            cfg.title.push_str(" - probe");
        }
        fn on_page_built(&self, page: &PageData) {
            assert!(!page.route.route_path.is_empty());
        }
    }
}
fn main() {
    let config = SiteConfig::from_toml("title = 'probe'").unwrap();
    assert_eq!(config.title, "probe");
    #[cfg(feature = "engine")]
    {
        use novel_core::{DirNovel, Novel};
        let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs");
        let site = DirNovel::new(docs)
            .config(config)
            .plugin(plugin::Example)
            .build()
            .unwrap();
        assert_eq!(site.config().title, "probe - probe");
        let page = site.page("/").unwrap();
        assert!(site.render_page(page).unwrap().contains("Plugin probe"));
    }
}
