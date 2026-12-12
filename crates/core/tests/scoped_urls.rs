#![cfg(feature = "engine")]
use std::fs;

use novel_core::{DirNovel, Novel};

#[test]
fn navigation_edit_links_aliases_and_feed_use_the_right_namespace() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let docs = root.join("docs/english");
    fs::create_dir_all(docs.join("posts")).unwrap();
    fs::write(docs.join("index.md"), "# Home").unwrap();
    fs::write(
        docs.join("posts/a.md"),
        "---\naliases: ['/old']\nlayout: doc\n---\n# Article",
    )
    .unwrap();
    fs::write(docs.join("posts/_collection.toml"), "per_page=1").unwrap();
    fs::write(
        root.join("novel.toml"),
        r#"
base = "/manual/"
site_url = "https://example.org/manual"
[pagination]
first_page_in_root = false
[theme]
edit_url = "https://example.org/edit/docs/"
[[theme.nav]]
text = "Article"
url = "/en/posts/a"
[i18n]
default_locale = "en"
[[i18n.locales]]
code = "en"
dir = "english"
name = "English"
"#,
    )
    .unwrap();
    let site = DirNovel::load(root)
        .unwrap()
        .with_standard_plugins()
        .build()
        .unwrap();
    assert!(site.dead_links().is_empty(), "{:?}", site.dead_links());
    assert_eq!(site.nav()[0].url, "/en/posts/a");
    let out = root.join("dist");
    site.write_to(&out).unwrap();
    let read = |path: &str| {
        fs::read_to_string(out.join(path))
            .unwrap()
            .replace("&#x2f;", "/")
            .replace("&#x2F;", "/")
    };
    assert!(
        read("en/posts/a/index.html").contains("https://example.org/edit/docs/english/posts/a.md")
    );
    assert!(read("en/old/index.html").contains("https://example.org/manual/en/posts/a"));
    assert!(read("en/posts/feed.xml").contains("https://example.org/manual/en/posts/page/1/"));
}

#[test]
fn generated_navigation_items_are_local_even_when_the_folder_is_a_locale() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join("docs/en/en")).unwrap();
    fs::write(root.path().join("docs/en/index.md"), "# Home").unwrap();
    fs::write(root.path().join("docs/en/en/topic.md"), "# Topic").unwrap();
    fs::write(
        root.path().join("novel.toml"),
        "[i18n]\ndefault_locale='en'\n[[i18n.locales]]\ncode='en'\nname='English'\ndir='en'",
    )
    .unwrap();
    let site = DirNovel::load(root.path()).unwrap().build().unwrap();
    assert_eq!(site.nav()[0].url, "/en/en/topic");
    assert!(site.dead_links().is_empty());
}
