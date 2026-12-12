#![cfg(feature = "engine")]
use std::fs;

use novel_core::{DirNovel, Novel};

#[test]
fn overwritten_bodies_are_absent_from_default_derived_outputs() {
    let temp = tempfile::tempdir().unwrap();
    let docs = temp.path().join("docs");
    fs::create_dir(&docs).unwrap();
    fs::write(docs.join("index.md"), "# Current").unwrap();
    fs::write(docs.join("legacy.md"), "# ObsoleteGlobal").unwrap();
    fs::write(
        docs.join("local.md"),
        "---\nredirect: /\n---\n# ObsoleteLocal",
    )
    .unwrap();
    let mut builder = DirNovel::new(&docs)
        .site_url("https://example.org")
        .with_standard_plugins();
    builder
        .config_mut()
        .redirects
        .insert("/legacy/".into(), "/".into());
    let site = builder.build().unwrap();
    let out = temp.path().join("dist");
    site.write_to(&out).unwrap();
    for old in ["local", "legacy"] {
        assert!(!out.join(format!("{old}.md")).exists());
        assert!(
            fs::read_to_string(out.join(old).join("index.html"))
                .unwrap()
                .contains("window.location.replace")
        );
    }
    assert!(!site.search_index_json().unwrap().contains("Obsolete"));
    for file in [
        "llms-full.txt",
        "llms.txt",
        "assets/search-index.json",
        "feed.xml",
        "feed.json",
        "sitemap.xml",
    ] {
        let body = fs::read_to_string(out.join(file)).unwrap();
        assert!(
            !body.contains("Obsolete") && !body.contains("/legacy") && !body.contains("/local"),
            "{file}"
        );
    }
}

#[test]
fn offline_revision_follows_rendered_bytes_and_static_assets() {
    let root = tempfile::tempdir().unwrap();
    let docs = root.path().join("docs");
    fs::create_dir(&docs).unwrap();
    fs::write(docs.join("index.md"), "# Home").unwrap();
    let mut builder = DirNovel::new(&docs).with_standard_plugins();
    fs::create_dir(docs.join("assets")).unwrap();
    fs::write(docs.join("assets/theme#dark.css"), "body{}").unwrap();
    builder.config_mut().pwa.enabled = true;
    builder.config_mut().theme.footer = Some("before".into());
    let out = root.path().join("dist");
    let read = || fs::read_to_string(out.join("service-worker.js")).unwrap();
    let site = builder.build().unwrap();
    site.write_to(&out).unwrap();
    let before = read();
    assert!(before.contains("theme%23dark.css"));
    assert!(before.contains("search-index.json"));
    site.write_to(&out).unwrap();
    assert_eq!(before, read());
    builder.config_mut().theme.footer = Some("after".into());
    builder.build().unwrap().write_to(&out).unwrap();
    let after = read();
    assert_ne!(before, after);
    fs::write(docs.join("banner.svg"), "<svg/>").unwrap();
    builder.build().unwrap().write_to(&out).unwrap();
    assert_ne!(after, read());
}

#[test]
fn redirects_without_an_output_plugin_keep_search_content() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("index.md"),
        "---\nredirect: /other\n---\n# StillHere",
    )
    .unwrap();
    let site = DirNovel::new(root.path()).build().unwrap();
    assert!(site.search_index_json().unwrap().contains("StillHere"));
}
