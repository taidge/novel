use crate::plugin::{BuiltSiteView, Plugin};
use crate::util::xml_escape;

pub struct SitemapPlugin;

impl Plugin for SitemapPlugin {
    fn name(&self) -> &str {
        "sitemap"
    }

    fn outputs(&self) -> &'static [crate::plugin::SiteOutput] {
        &[crate::plugin::SiteOutput::Sitemap]
    }

    fn output(&self) -> Option<&dyn crate::plugin::OutputPlugin> {
        Some(self)
    }
}

impl crate::plugin::OutputPlugin for SitemapPlugin {
    fn generate_files(
        &self,
        site: &BuiltSiteView<'_>,
    ) -> anyhow::Result<crate::plugin::OutputFiles> {
        Ok(match generate_sitemap_xml(site) {
            Some(xml) => vec![("sitemap.xml".to_string(), xml.into_bytes())],
            None => vec![],
        })
    }
}

pub fn generate_sitemap_xml(site: &BuiltSiteView) -> Option<String> {
    let base_url = site.config.site_url.as_deref()?.trim_end_matches('/');
    if base_url.is_empty() {
        return None;
    }

    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str("<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");

    for page in site.content_pages() {
        // Respect per-page noindex — exclude from sitemap entirely.
        if page.frontmatter.noindex {
            continue;
        }
        let route = &page.route.route_path;
        let loc = crate::util::join_site_url(base_url, &site.config.base, route);

        xml.push_str("  <url>\n");
        xml.push_str(&format!("    <loc>{}</loc>\n", xml_escape(&loc)));
        if let Some(ref date) = page.git_updated_at {
            xml.push_str(&format!("    <lastmod>{}</lastmod>\n", date));
        }
        let priority = if page.frontmatter.layout.as_deref() == Some("home") {
            "1.0"
        } else {
            "0.7"
        };
        xml.push_str(&format!("    <priority>{}</priority>\n", priority));
        xml.push_str("  </url>\n");
    }

    xml.push_str("</urlset>\n");
    Some(xml)
}
