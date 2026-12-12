#![cfg(feature = "engine")]

use std::fs;

use novel_core::error::NovelResult;
use novel_core::template::{RenderContext, TemplateRenderer};
use novel_core::{DirNovel, Novel, SitePage};

struct InspectList;
impl TemplateRenderer for InspectList {
    fn render(&self, template: &str, ctx: &RenderContext<'_>) -> NovelResult<String> {
        let Some(list) = ctx.paginator else {
            return Ok(String::new());
        };
        let mut out = format!(
            "{template} | {} | {}/{} | {} | {} | {}",
            ctx.list_title.as_deref().unwrap(),
            list.current,
            list.total_pages,
            list.total_items,
            list.prev_url.as_deref().unwrap_or("-"),
            list.next_url.as_deref().unwrap_or("-")
        );
        for item in &list.items {
            out.push_str(&format!(
                "\n{} {}",
                item.title,
                item.summary_html.as_deref().unwrap_or("-")
            ));
        }
        Ok(out)
    }
}

#[test]
fn lists_preserve_group_order_summary_policy_and_page_boundaries() {
    let root = tempfile::tempdir().unwrap();
    let docs = root.path().join("docs");
    let posts = docs.join("posts");
    fs::create_dir_all(&posts).unwrap();
    fs::create_dir(docs.join("empty")).unwrap();
    fs::write(docs.join("empty/_collection.toml"), "").unwrap();
    fs::write(
        root.path().join("novel.toml"),
        "[taxonomies.tags]\nper_page = 2\n",
    )
    .unwrap();
    fs::write(
        posts.join("_collection.toml"),
        "list_layout='cards'\nsort_by='title'\norder='asc'\nper_page=2",
    )
    .unwrap();

    for (name, date) in [
        ("A", "2024-02-01"),
        ("B", "2023-12-31"),
        ("C", "2024-02-11"),
    ] {
        fs::write(posts.join(format!("{name}.md")),format!(
            "---\ntitle: {name}\nseries: Tutorial\npublished_at: \"{date}\"\ndescription: \"a & b\"\ntaxonomies:\n  tags: [rust]\n---\nBody"
        )).unwrap();
    }

    let site = DirNovel::load(root.path())
        .unwrap()
        .with_renderer(InspectList)
        .build()
        .unwrap();
    let out = root.path().join("dist");
    site.write_to(&out).unwrap();
    let read = |key: &str| fs::read_to_string(out.join(key).join("index.html")).unwrap();
    assert_eq!(read("empty"), "list.html | Empty | 1/1 | 0 | - | -");
    assert_eq!(
        read("posts"),
        "cards.html | Posts | 1/2 | 3 | - | /posts/page/2/\nA <p>a &amp; b</p>\nB <p>a &amp; b</p>"
    );
    assert_eq!(
        read("posts/page/2"),
        "cards.html | Posts | 2/2 | 3 | /posts/ | -\nC <p>a &amp; b</p>"
    );
    assert_eq!(
        read("series/tutorial"),
        "list.html | Series: Tutorial | 1/1 | 3 | - | -\nB -\nA -\nC -"
    );
    assert_eq!(
        read("archive/2024/02"),
        "list.html | Archive: 2024-02 | 1/1 | 2 | - | -\nC -\nA -"
    );
    assert_eq!(
        read("archive/2024"),
        "list.html | Archive: 2024 | 1/1 | 2 | - | -\nC -\nA -"
    );
    assert_eq!(
        read("archive/2023"),
        "list.html | Archive: 2023 | 1/1 | 1 | - | -\nB -"
    );
    assert_eq!(
        read("tags/rust"),
        "list.html | tags: rust | 1/2 | 3 | - | /tags/rust/page/2/\nC -\nA -"
    );
    assert_eq!(
        read("tags/rust/page/2"),
        "list.html | tags: rust | 2/2 | 3 | /tags/rust/ | -\nB -"
    );
}

#[test]
fn every_page_renders_identically_by_route_and_on_disk() {
    for first_in_root in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let docs = root.path().join("docs");
        let posts = docs.join("posts");
        fs::create_dir_all(&posts).unwrap();
        fs::write(
            root.path().join("novel.toml"),
            "base='/manual/'\n[taxonomies.tags]\nper_page=1",
        )
        .unwrap();
        fs::write(posts.join("_collection.toml"), "per_page=1").unwrap();
        fs::write(docs.join("index.md"), "# Home").unwrap();
        for article in ["one", "two"] {
            fs::write(
                posts.join(format!("{article}.md")),
                format!("---\ntaxonomies:\n  tags: [rust]\n---\n# {article}"),
            )
            .unwrap();
        }
        let mut builder = DirNovel::load(root.path()).unwrap();
        builder.config_mut().pagination.first_page_in_root = first_in_root;
        let site = builder.build().unwrap();
        let out = root.path().join("dist");
        site.write_to(&out).unwrap();

        assert!(matches!(site.route("/"), Some(SitePage::Content(_))));
        assert!(matches!(site.route("/tags"), Some(SitePage::Terms(_))));
        assert!(site.route("/manual/posts/").is_none());
        assert!(site.route("//").is_none());
        assert_eq!(site.pages().len(), 3);
        assert_eq!(site.routes().count(), 8);
        assert_eq!(site.generated_route_paths().count(), 5);
        for base in ["/posts/", "/tags/rust/"] {
            let numbered = format!("{base}page/1/");
            let (first, absent) = if first_in_root {
                (base, numbered.as_str())
            } else {
                (numbered.as_str(), base)
            };
            assert!(site.route(absent).is_none());
            assert!(site.page(first).is_none());
            let Some(SitePage::List(list)) = site.route(first) else {
                panic!("missing first list page {first}");
            };
            assert_eq!(list.paginator.current, 1);
            assert_eq!(list.paginator.next_url, Some(format!("{base}page/2/")));
        }

        for page in site.routes() {
            let route = page.route_path();
            let found = site.route(route).unwrap();
            assert_eq!(found.title(), page.title());
            assert_eq!(found.route_path(), route);
            let path = out.join(route.trim_matches('/')).join("index.html");
            assert_eq!(
                site.render_page(found).unwrap(),
                fs::read_to_string(path).unwrap(),
                "{route}"
            );
        }
    }
}
