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
