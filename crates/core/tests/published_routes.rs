#![cfg(feature = "engine")]

use std::fs;
use std::path::Path;

use novel_core::{DirNovel, Novel};

fn write(root: &Path, name: &str, content: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

#[test]
fn scopes_keep_generated_pages_assets_and_navigation_in_the_same_locale() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write(
        root,
        "novel.toml",
        r#"
base = "/handbook/"
site_url = "https://site.invalid"
[markdown]
check_dead_links = true
[markdown_mirror]
enabled = true
strip_frontmatter = false
[taxonomies.tags]
[i18n]
default_locale = "en"
[[i18n.locales]]
code = "en"
name = "English"
dir = "english"
[[i18n.locales]]
code = "zh"
name = "中文"
dir = "chinese"
title = "本地手册"
"#,
    );
    for (dir, title) in [("english", "English article"), ("chinese", "中文文章")] {
        write(root, &format!("docs/{dir}/index.md"), "# Home");
        write(
            root,
            &format!("docs/{dir}/posts/_collection.toml"),
            "per_page = 1",
        );
        write(
            root,
            &format!("docs/{dir}/posts/one.md"),
            &format!(
                "---\ntitle: {title}\ntaxonomies:\n  tags: [rust]\n---\n\n[Two](./two.md?q=1#two) ![diagram](./demo.svg) [Term](/tags/rust/)"
            ),
        );
        write(root, &format!("docs/{dir}/posts/two.md"), "# Two");
        write(root, &format!("docs/{dir}/posts/demo.svg"), "<svg/>");
    }
    let site = DirNovel::load(root)
        .unwrap()
        .plugin(|| novel_core::plugins::FeedPlugin)
        .plugin(|| novel_core::plugins::MarkdownMirrorPlugin)
        .build()
        .unwrap();
    let article = site.page("/zh/posts/one").unwrap();
    assert_eq!(
        article.route.absolute_path.as_deref(),
        Some(root.join("docs/chinese/posts/one.md").as_path())
    );
    assert_eq!(article.route.relative_path, "posts/one.md");
    assert_eq!(article.frontmatter.layout.as_deref(), Some("blog"));
    assert!(article.content_html.contains("/zh/posts/two?q=1#two"));
    assert!(article.content_html.contains("/zh/posts/demo.svg"));
    let output = root.join("dist");
    site.write_to(&output).unwrap();
    let html = fs::read_to_string(output.join("zh/posts/index.html"))
        .unwrap()
        .replace("&#x2f;", "/");
    assert!(html.contains("lang=\"zh\""));
    assert!(html.contains("本地手册"));
    assert!(html.contains("/handbook/zh/posts/"));
    assert!(!html.contains("English article"));
    assert!(output.join("zh/posts/page/2/index.html").is_file());
    assert!(output.join("en/tags/rust/index.html").is_file());
    assert!(output.join("zh/posts/demo.svg").is_file());
    let mirrored = fs::read_to_string(output.join("zh/posts/one.md")).unwrap();
    assert_eq!(
        mirrored,
        fs::read_to_string(root.join("docs/chinese/posts/one.md")).unwrap()
    );
    let feed = fs::read_to_string(output.join("zh/posts/feed.xml")).unwrap();
    assert!(feed.contains("中文文章") && !feed.contains("English article"));
}

#[test]
fn publication_rules_precede_sidebar_pagination_and_link_validation() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write(root, "docs/guide/a.md", "# First");
    write(
        root,
        "docs/guide/b.md",
        "---\ntitle: Hidden Title\ndraft: true\n---",
    );
    write(root, "docs/guide/c.md", "# Third");
    write(root, "docs/guide/_meta.json", r#"["a","b","c"]"#);
    write(root, "docs/hidden/_collection.toml", "publish = false");
    write(root, "docs/hidden/x.md", "# Hidden collection");
    let site = DirNovel::load(root).unwrap().build().unwrap();
    let a = site.page("/guide/a").unwrap();
    assert_eq!(a.next_page.as_ref().unwrap().url, "/guide/c");
    assert!(!site.render_page(a).unwrap().contains("Hidden Title"));
    assert!(site.dead_links().is_empty());
    assert!(site.page("/hidden/x").is_none());
    assert!(site.page("/guide/b").is_none());

    write(root, "docs/guide/a.md", "[Hidden](./b.md)");
    write(root, "novel.toml", "[markdown]\ncheck_dead_links = true");
    let err = DirNovel::load(root).unwrap().build().err().unwrap();
    assert!(err.to_string().contains("/guide/a -> /guide/b"));
}

#[test]
fn duplicate_physical_output_fails_before_writing() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write(root, "docs/guide.md", "# Guide");
    write(root, "docs/guide/index.md", "# Other Guide");
    let err = DirNovel::load(root)
        .unwrap()
        .build()
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("Conflicting output")
            && err.contains("guide.md")
            && err.contains("guide/index.md")
    );

    fs::remove_file(root.join("docs/guide.md")).unwrap();
    write(root, "docs/guide/_collection.toml", "per_page = 1");
    let err = DirNovel::load(root)
        .unwrap()
        .build()
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("Conflicting output") && err.contains("guide/index.md"));
}

#[test]
fn static_html_cannot_take_a_page_route() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write(root, "docs/guide.md", "# Guide");
    write(root, "docs/guide/index.html", "manual override");
    let error = DirNovel::load(root)
        .unwrap()
        .build()
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("guide.md") && error.contains("guide/index.html"));
}

#[test]
fn redirects_can_replace_pages_but_other_outputs_cannot_overwrite_one_another() {
    use novel_core::plugins::{RedirectsPlugin, RobotsPlugin};
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write(root, "docs/index.md", "# Home");
    write(root, "docs/old.md", "---\nredirect: /\n---\n# Old");
    let mut builder = DirNovel::load(root)
        .unwrap()
        .plugin(|| RedirectsPlugin)
        .plugin(|| RobotsPlugin);
    let output = root.join("dist");
    builder.build().unwrap().write_to(&output).unwrap();
    let redirect = fs::read_to_string(output.join("old/index.html")).unwrap();
    assert!(redirect.contains("window.location.replace"));

    for path in ["assets/main.js", "robots.txt"] {
        let input = format!("docs/{path}");
        write(root, &input, "unintended override");
        let error = builder
            .build()
            .unwrap()
            .write_to(&output)
            .unwrap_err()
            .to_string();
        assert!(error.contains("Conflicting output"), "{error}");
        assert_ne!(
            fs::read_to_string(output.join(path)).unwrap(),
            "unintended override"
        );
        fs::remove_file(root.join(input)).unwrap();
    }
}

#[test]
fn version_and_locale_scopes_compose_including_the_root_redirect() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write(
        root,
        "novel.toml",
        r#"
base = "/book/"
[versions]
current = "current"
[[versions.items]]
code = "current"
dir = "new"
path = "/v/current"
[[versions.items]]
code = "old"
dir = "old"
[i18n]
default_locale = "en-US"
[[i18n.locales]]
code = "en-US"
dir = "english"
name = "English"
"#,
    );
    for dir in ["new", "old"] {
        write(
            root,
            &format!("docs/{dir}/english/index.md"),
            "# Version home",
        );
        write(
            root,
            &format!("docs/{dir}/english/posts/_collection.toml"),
            "per_page = 2",
        );
        write(root, &format!("docs/{dir}/english/posts/a.md"), "# A");
    }
    let site = DirNovel::load(root).unwrap().build().unwrap();
    let old = site.page("/old/en-US/posts/a").unwrap();
    assert!(
        old.version_links
            .iter()
            .any(|v| v.url == "/v/current/en-US/posts/a")
    );
    assert!(
        site.generated_route_paths()
            .any(|v| v == "/old/en-US/posts/")
    );
    let output = root.join("dist");
    site.write_to(&output).unwrap();
    let redirect = fs::read_to_string(output.join("index.html")).unwrap();
    assert!(redirect.contains("/book/v/current/en-US/"));
}

#[test]
fn sidebar_prefixes_match_complete_path_segments() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write(
        root,
        "novel.toml",
        r#"
[[theme.sidebar."/"]]
type = "link"
text = "Root sidebar marker"
url = "/guidebook"
[[theme.sidebar."/guide"]]
type = "link"
text = "Guide sidebar marker"
url = "/guide"
[[theme.sidebar."/guide/nested/"]]
type = "link"
text = "Nested sidebar marker"
url = "/guide/nested/article"
"#,
    );
    let cases = [
        ("/guide", "Guide sidebar marker"),
        ("/guide/topic", "Guide sidebar marker"),
        ("/guide/nested/article", "Nested sidebar marker"),
        ("/guidebook", "Root sidebar marker"),
    ];
    for (route, _) in cases {
        write(root, &format!("docs{route}.md"), "# Article");
    }
    let site = DirNovel::load(root).unwrap().build().unwrap();
    for (route, expected) in cases {
        let html = site.render_page(site.page(route).unwrap()).unwrap();
        assert!(html.contains(expected), "{route} should render {expected}");
    }
}
