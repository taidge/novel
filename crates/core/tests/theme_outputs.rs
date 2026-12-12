#![cfg(feature = "engine")]
use novel_core::{DirNovel, Novel};

#[test]
fn theme_exposes_only_enabled_outputs_and_visible_regions() {
    let root = tempfile::tempdir().unwrap();
    let docs = root.path().join("docs");
    std::fs::create_dir(&docs).unwrap();
    std::fs::write(docs.join("index.md"), "# Page\n\n## Section").unwrap();
    std::fs::write(
        docs.join("plain.md"),
        "---\nnavbar: false\nsidebar: false\noutline: false\n---\n\n# Page\n\n## Section",
    )
    .unwrap();
    std::fs::write(docs.join("mobile.md"), "---\nnavbar: false\n---\n# Mobile").unwrap();
    let mut builder = DirNovel::new(&docs).site_url("https://example.org");
    builder.config_mut().pwa.enabled = true;
    let minimal = builder.build().unwrap();
    let full = builder.with_standard_plugins().build().unwrap();
    let render = |site: &novel_core::BuiltSite, route: &str| {
        site.render_page(site.page(route).unwrap()).unwrap()
    };
    let without = render(&minimal, "/");
    let with = render(&full, "/");
    for resource in [
        "search-input",
        "markdown-source-link",
        "manifest.webmanifest",
        "feed.xml",
        "sitemap.xml",
    ] {
        assert!(!without.contains(resource), "{resource}");
        assert!(with.contains(resource), "{resource}");
    }
    let mobile = render(&full, "/mobile");
    assert!(mobile.contains("class=\"sidebar-toggle\""));
    assert!(mobile.contains("class=\"sidebar-overlay\""));
    assert!(!mobile.contains("class=\"navbar\""));
    let plain = render(&full, "/plain");
    for region in ["class=\"navbar\"", "class=\"sidebar\"", "class=\"toc\""] {
        assert!(with.contains(region), "{region}");
        assert!(!plain.contains(region), "{region}");
    }
}
