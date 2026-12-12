#![cfg(feature = "engine")]

use novel_core::{DirNovel, Novel};

#[test]
fn fragments_resolve_to_unique_final_ids_and_root_must_exist() {
    let temp = tempfile::tempdir().unwrap();
    let docs = temp.path().join("docs");
    std::fs::create_dir(&docs).unwrap();
    std::fs::write(
        docs.join("a.md"),
        "## X\n\n## X\n\n## X-2\n\n[bad](#missing) [home](/)",
    )
    .unwrap();
    std::fs::write(docs.join("b.md"), "[ok](a.md#x-2-2) [bad](a.md#absent)").unwrap();
    let site = DirNovel::new(&docs).build().unwrap();
    let ids: Vec<_> = site
        .page("/a")
        .unwrap()
        .toc
        .iter()
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(ids, ["x", "x-2", "x-2-2"]);
    assert_eq!(
        site.dead_links(),
        ["/a -> #missing", "/a -> /", "/b -> /a#absent"]
    );
}

#[test]
fn strict_links_accept_template_anchors_on_this_and_other_pages() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("index.md"),
        "[Here](#main-content) [There](guide.md#main-content)",
    )
    .unwrap();
    std::fs::write(root.path().join("guide.md"), "# Guide").unwrap();
    let mut builder = DirNovel::new(root.path());
    builder.config_mut().markdown.check_dead_links = true;
    assert!(builder.build().unwrap().dead_links().is_empty());
}

#[test]
fn missing_embeds_fail_the_build() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(
        temp.path().join("index.md"),
        "~~~rs file=\"missing.rs\"\n~~~",
    )
    .unwrap();
    let error = DirNovel::new(temp.path()).build().err().unwrap();
    assert!(error.to_string().contains("missing.rs"));
}

#[test]
fn fragments_follow_published_paths_and_ignore_context_free_navigation() {
    let root = tempfile::tempdir().unwrap();
    let docs = root.path().join("docs");
    std::fs::create_dir_all(docs.join("docs")).unwrap();
    std::fs::write(
        root.path().join("novel.toml"),
        "base='/docs/'\n[[theme.nav]]\ntext='Jump'\nurl='#main-content'",
    )
    .unwrap();
    std::fs::write(
        docs.join("foo.md"),
        "<span id=target>Text</span>\n\n[Here](#target)",
    )
    .unwrap();
    std::fs::write(docs.join("docs/foo.md"), "## Other").unwrap();
    std::fs::write(docs.join("index.md"), "[Jump](/docs/foo#target)").unwrap();
    let site = DirNovel::load(root.path()).unwrap().build().unwrap();
    assert_eq!(site.dead_links(), Vec::<String>::new());
}
