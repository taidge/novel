use std::collections::BTreeSet;

use crate::model::page::PageData;
use crate::plugin::{BuiltSiteView, Plugin};
use crate::util::xml_escape;

pub struct FeedPlugin;

impl Plugin for FeedPlugin {
    fn name(&self) -> &str {
        "feed"
    }

    fn outputs(&self) -> &'static [crate::plugin::SiteOutput] {
        &[crate::plugin::SiteOutput::Feed]
    }

    fn output(&self) -> Option<&dyn crate::plugin::OutputPlugin> {
        Some(self)
    }
}

impl crate::plugin::OutputPlugin for FeedPlugin {
    fn generate_files(
        &self,
        site: &BuiltSiteView<'_>,
    ) -> anyhow::Result<crate::plugin::OutputFiles> {
        let mut out = Vec::new();
        if let Some(xml) = generate_feed_xml(site) {
            out.push(("feed.xml".to_string(), xml.into_bytes()));
        }
        if let Some(json) = generate_json_feed(site) {
            out.push(("feed.json".to_string(), json.into_bytes()));
        }

        // Per-collection feeds: one feed.xml per collection that has the
        // `feed = true` flag in its _collection.toml. Discovered by scanning
        // pages for `collection` field.
        let collections: BTreeSet<String> = site
            .content_pages()
            .filter_map(|p| p.collection.clone())
            .collect();
        for col in collections {
            if let Some(xml) = generate_collection_feed_xml(site, &col) {
                out.push((format!("{}/feed.xml", col), xml.into_bytes()));
            }
        }
        Ok(out)
    }
}

/// Generate a [JSON Feed v1.1](https://www.jsonfeed.org/version/1.1/) for the
/// whole site. Returns `None` when `site_url` is not configured.
pub fn generate_json_feed(site: &BuiltSiteView) -> Option<String> {
    let base_url = site.config.site_url.as_deref()?.trim_end_matches('/');
    if base_url.is_empty() {
        return None;
    }

    let items: Vec<serde_json::Value> = site
        .content_pages()
        .filter(|p| !matches!(p.frontmatter.layout.as_deref(), Some("home") | Some("404")))
        .map(|p| {
            let url = crate::util::join_site_url(base_url, &site.config.base, &p.route.route_path);
            let mut item = serde_json::json!({
                "id": url,
                "url": url,
                "title": p.title,
            });
            if !p.description.is_empty() {
                item["summary"] = serde_json::Value::String(p.description.clone());
            }
            if let Some(ref s) = p.summary_html {
                item["content_html"] = serde_json::Value::String(s.clone());
            }
            if let Some(date) = p
                .published_at
                .as_deref()
                .or(p.git_updated_at.as_deref())
                .and_then(crate::dates::feed_timestamp)
            {
                item["date_published"] = serde_json::Value::String(date);
            }
            if let Some(tags) = p.frontmatter.taxonomies.get("tags")
                && !tags.is_empty()
            {
                item["tags"] = serde_json::Value::from(tags.clone());
            }
            item
        })
        .collect();

    let feed = serde_json::json!({
        "version": "https://jsonfeed.org/version/1.1",
        "title": site.config.title,
        "description": site.config.description,
        "home_page_url": crate::util::join_site_url(base_url, &site.config.base, "/"),
        "feed_url": crate::util::join_site_url(base_url, &site.config.base, "/feed.json"),
        "items": items,
    });
    serde_json::to_string_pretty(&feed).ok()
}

pub fn generate_feed_xml(site: &BuiltSiteView) -> Option<String> {
    let base_url = site.config.site_url.as_deref()?.trim_end_matches('/');
    if base_url.is_empty() {
        return None;
    }

    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str("<feed xmlns=\"http://www.w3.org/2005/Atom\">\n");
    xml.push_str(&format!(
        "  <title>{}</title>\n",
        xml_escape(&site.config.title)
    ));
    xml.push_str(&format!(
        "  <subtitle>{}</subtitle>\n",
        xml_escape(&site.config.description)
    ));
    let home_url = crate::util::join_site_url(base_url, &site.config.base, "/");
    let feed_url = crate::util::join_site_url(base_url, &site.config.base, "/feed.xml");
    xml.push_str(&format!(
        "  <link href=\"{}\" rel=\"alternate\"/>\n",
        xml_escape(&home_url)
    ));
    xml.push_str(&format!(
        "  <link href=\"{}\" rel=\"self\"/>\n",
        xml_escape(&feed_url)
    ));
    xml.push_str(&format!("  <id>{}</id>\n", xml_escape(&home_url)));

    for page in site.content_pages() {
        if matches!(
            page.frontmatter.layout.as_deref(),
            Some("home") | Some("404")
        ) {
            continue;
        }
        let url = crate::util::join_site_url(base_url, &site.config.base, &page.route.route_path);
        xml.push_str("  <entry>\n");
        xml.push_str(&format!("    <title>{}</title>\n", xml_escape(&page.title)));
        xml.push_str(&format!("    <link href=\"{}\"/>\n", xml_escape(&url)));
        xml.push_str(&format!("    <id>{}</id>\n", xml_escape(&url)));
        append_updated(&mut xml, page);
        if !page.description.is_empty() {
            xml.push_str(&format!(
                "    <summary>{}</summary>\n",
                xml_escape(&page.description)
            ));
        }
        xml.push_str("  </entry>\n");
    }

    xml.push_str("</feed>\n");
    Some(xml)
}

/// Build an Atom feed scoped to a single collection.
pub fn generate_collection_feed_xml(site: &BuiltSiteView, collection: &str) -> Option<String> {
    let base_url = site.config.site_url.as_deref()?.trim_end_matches('/');
    if base_url.is_empty() {
        return None;
    }

    let entries: Vec<&PageData> = site
        .content_pages()
        .filter(|p| p.collection.as_deref() == Some(collection))
        .collect();
    if entries.is_empty() {
        return None;
    }

    let title = format!("{} — {}", site.config.title, collection);
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str("<feed xmlns=\"http://www.w3.org/2005/Atom\">\n");
    xml.push_str(&format!("  <title>{}</title>\n", xml_escape(&title)));
    let collection_home = crate::util::join_site_url(
        base_url,
        &site.config.base,
        &crate::pagination::first_page_url(&format!("/{collection}/"), &site.config.pagination),
    );
    let collection_feed = crate::util::join_site_url(
        base_url,
        &site.config.base,
        &format!("/{collection}/feed.xml"),
    );
    xml.push_str(&format!(
        "  <link href=\"{}\" rel=\"alternate\"/>\n",
        xml_escape(&collection_home)
    ));
    xml.push_str(&format!(
        "  <link href=\"{}\" rel=\"self\"/>\n",
        xml_escape(&collection_feed)
    ));
    xml.push_str(&format!("  <id>{}</id>\n", xml_escape(&collection_home)));

    for page in entries {
        let url = crate::util::join_site_url(base_url, &site.config.base, &page.route.route_path);
        xml.push_str("  <entry>\n");
        xml.push_str(&format!("    <title>{}</title>\n", xml_escape(&page.title)));
        xml.push_str(&format!("    <link href=\"{}\"/>\n", xml_escape(&url)));
        xml.push_str(&format!("    <id>{}</id>\n", xml_escape(&url)));
        append_updated(&mut xml, page);
        if let Some(ref summary) = page.summary_html {
            xml.push_str(&format!(
                "    <summary type=\"html\">{}</summary>\n",
                xml_escape(summary)
            ));
        } else if !page.description.is_empty() {
            xml.push_str(&format!(
                "    <summary>{}</summary>\n",
                xml_escape(&page.description)
            ));
        }
        xml.push_str("  </entry>\n");
    }

    xml.push_str("</feed>\n");
    Some(xml)
}

fn append_updated(xml: &mut String, page: &PageData) {
    if let Some(date) = page
        .frontmatter
        .updated_at
        .as_deref()
        .or(page.git_updated_at.as_deref())
        .or(page.published_at.as_deref())
        .and_then(crate::dates::feed_timestamp)
    {
        xml.push_str(&format!("    <updated>{date}</updated>\n"));
    }
}
