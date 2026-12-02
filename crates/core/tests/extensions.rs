#![cfg(feature = "engine")]

use std::fs;
use std::path::Path;

use novel_core::config::SiteConfig;
use novel_core::error::NovelResult;
use novel_core::template::{RenderContext, TemplateRenderer};
use novel_core::{DirNovel, EmbedNovel, Novel};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "tests/fixtures/custom_renderer"]
struct EmbeddedDocs;

struct MarkerRenderer;

impl TemplateRenderer for MarkerRenderer {
    fn render(&self, name: &str, context: &RenderContext<'_>) -> NovelResult<String> {
        let title = context.page.map_or("no page", |page| page.title.as_str());
        Ok(format!(
            "{name} | {title} | {}",
            context.edit_url.as_deref().unwrap_or("no edit")
        ))
    }
}

#[test]
fn custom_renderers_receive_page_and_error_contexts_from_both_sources() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/custom_renderer");
    let mut disk = DirNovel::new(root).with_renderer(MarkerRenderer);
    // Explicitly selecting a renderer bypasses named-backend lookup.
    disk.config_mut().template_engine = "custom".into();
    disk.config_mut().theme.edit_url = Some("https://example.org/edit/".into());
    let embedded = EmbedNovel::<EmbeddedDocs>::new()
        .config(SiteConfig {
            theme: disk.current_config().theme.clone(),
            template_engine: "custom".into(),
            ..Default::default()
        })
        .with_renderer(MarkerRenderer)
        .build()
        .unwrap();
    for site in [disk.build().unwrap(), disk.build().unwrap(), embedded] {
        let output = tempfile::tempdir().unwrap();
        let dir = output.path().join("dist");
        site.write_to(&dir).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("index.html")).unwrap(),
            "doc.html | Welcome | https://example.org/edit/index.md"
        );
        assert_eq!(
            fs::read_to_string(dir.join("404.html")).unwrap(),
            "404.html | no page | no edit"
        );
    }
}

#[test]
fn standard_plugins_select_the_cli_outputs_only_when_requested() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/custom_renderer");
    let plain = DirNovel::new(&root).build().unwrap();
    let preset = DirNovel::new(root).with_standard_plugins().build().unwrap();
    let embedded = EmbedNovel::<EmbeddedDocs>::new()
        .with_standard_plugins()
        .build()
        .unwrap();
    for (site, enabled) in [(plain, false), (preset, true), (embedded, true)] {
        let output = tempfile::tempdir().unwrap();
        let dir = output.path().join("dist");
        site.write_to(&dir).unwrap();
        assert_eq!(dir.join("assets/search-index.json").is_file(), enabled);
        assert_eq!(dir.join("llms.txt").is_file(), enabled);
    }
}
