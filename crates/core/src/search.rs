use std::sync::LazyLock;

use regex::Regex;

use crate::model::page::PageData;
use crate::model::search::{SearchIndexEntry, SearchSection};
use crate::util::strip_html_tags;

// Locate the anchored headings emitted by Markdown and Typst after HTML
// transforms. Keeping the entire match lets us slice each body exactly once.
static HEADING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<h[2-4]\b[^>]*?\sid\s*=\s*["']([^"']+)["'][^>]*>(.*?)</h[2-4]\s*>"#)
        .expect("valid heading pattern")
});

/// A page stores its introduction and its sections, without duplicating the
/// section bodies in a page-sized search field.
pub fn generate_search_index<'a>(
    pages: impl IntoIterator<Item = &'a PageData>,
) -> Vec<SearchIndexEntry> {
    pages
        .into_iter()
        .map(|page| {
            let (content, mut sections) = split_content(&page.content_html);
            let labels: std::collections::HashMap<_, _> = page
                .toc
                .iter()
                .map(|item| (item.id.as_str(), item.text.as_str()))
                .collect();
            for section in &mut sections {
                if let Some(label) = labels.get(section.anchor.as_str()) {
                    section.heading = (*label).to_owned();
                }
            }
            SearchIndexEntry {
                route_path: page.route.route_path.clone(),
                title: page.title.clone(),
                description: page.description.clone(),
                content,
                sections,
            }
        })
        .collect()
}

fn split_content(html: &str) -> (String, Vec<SearchSection>) {
    let mut headings = HEADING
        .captures_iter(html)
        .map(|heading| {
            let range = heading.get(0).expect("matched heading").range();
            let (_, [anchor, label]) = heading.extract();
            let label = label
                .split_once("<a class=\"header-anchor\"")
                .map_or(label, |(title, _)| title);
            (range, anchor, label)
        })
        .peekable();
    let first = headings.peek().map_or(html.len(), |h| h.0.start);
    let lead = search_text(&html[..first]);
    let mut sections = Vec::new();
    while let Some((range, anchor, label)) = headings.next() {
        let end = headings.peek().map_or(html.len(), |h| h.0.start);
        sections.push(SearchSection {
            heading: search_text(label),
            anchor: anchor.to_owned(),
            content: search_text(&html[range.end..end]),
        });
    }
    (lead, sections)
}

// Decode only after removing markup, so generic types and HTML code
// examples remain searchable as the reader sees them.
fn search_text(html: &str) -> String {
    let plain = strip_html_tags(html);
    if !plain.contains('&') {
        return plain;
    }
    plain
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_partition_the_final_html_and_keep_empty_headings() {
        let (lead, sections) = split_content(concat!(
            "<p>第一段</p><div data-id=\"example\"></div>",
            "<h2 id=\"intro\">Start <a class=\"header-anchor\" href=\"#intro\">#</a></h2>",
            "<h3 class=\"part\" id='example'>Using <code>Vec&lt;T&gt;</code></h3>",
            "<pre><span>fn demo()</span> -&gt; Vec&lt;T&gt;</pre>",
            "<h4 id=\"last\">最后</h4><p>尾段</p>"
        ));
        assert_eq!(lead, "第一段");
        assert_eq!(sections.len(), 3);
        assert_eq!(sections[0].heading, "Start");
        assert_eq!(sections[0].content, "");
        assert_eq!(sections[1].heading, "Using Vec<T>");
        assert_eq!(sections[1].anchor, "example");
        assert_eq!(sections[1].content, "fn demo() -> Vec<T>");
        assert_eq!(sections[2].heading, "最后");
        assert_eq!(sections[2].content, "尾段");
    }

    #[test]
    fn unanchored_content_is_still_searchable() {
        let (lead, sections) = split_content("<h2>Heading</h2> <p>Text &amp; note</p>");
        assert_eq!(lead, "Heading Text & note");
        assert!(sections.is_empty());
    }
}
