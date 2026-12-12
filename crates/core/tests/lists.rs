#![cfg(feature = "engine")]

use std::fs;

use novel_core::error::NovelResult;
use novel_core::template::{RenderContext, TemplateRenderer};
use novel_core::{DirNovel, Novel};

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
