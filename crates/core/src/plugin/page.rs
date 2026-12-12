use std::path::Path;

use crate::config::SiteConfig;
use crate::model::content::FrontMatter;
use crate::model::page::{PageData, RouteMeta, TocItem};

/// Rendered source content before the site has resolved navigation and scope prefixes.
#[derive(Debug)]
pub struct ParsedPage {
    pub route: RouteMeta,
    pub title: String,
    pub description: String,
    pub content_html: String,
    pub toc: Vec<TocItem>,
    pub frontmatter: FrontMatter,
    pub summary_html: Option<String>,
    pub(crate) embedded_files: Vec<std::path::PathBuf>,
    pub(crate) markdown_source: Option<std::sync::Arc<str>>,
}

impl ParsedPage {
    pub(crate) fn into_page(self, collection: Option<String>) -> PageData {
        let words = crate::util::strip_html_tags(&self.content_html)
            .split_whitespace()
            .count() as u32;
        PageData {
            route: self.route,
            title: self.title,
            description: self.description,
            content_html: self.content_html,
            markdown_source: self.markdown_source,
            toc: self.toc,
            published_at: self.frontmatter.published_at.clone(),
            frontmatter: self.frontmatter,
            summary_html: self.summary_html,
            collection,
            word_count: Some(words),
            reading_time: Some((words / 200).max(1)),
            git_updated_at: None,
            prev_page: None,
            next_page: None,
            breadcrumbs: Vec::new(),
            translations: Vec::new(),
            version_links: Vec::new(),
        }
    }
}

/// Inputs to virtual page generation for one locale/version scope.
pub struct PageInputs<'a> {
    pub scope: super::ScopeInputs<'a>,
    pub config: &'a SiteConfig,
    pub pages: &'a [ParsedPage],
    pub project_root: Option<&'a Path>,
}

/// A plugin-authored page. The route starts with `/` and is local to the current scope.
/// Supply final HTML; virtual pages do not pass through the source parsing hooks.
#[derive(Debug)]
pub struct VirtualPage {
    pub route_path: String,
    pub frontmatter: FrontMatter,
    pub content_html: String,
    pub toc: Vec<TocItem>,
    pub summary_html: Option<String>,
}

impl VirtualPage {
    pub fn new(
        route: impl Into<String>,
        title: impl Into<String>,
        html: impl Into<String>,
    ) -> Self {
        Self {
            route_path: route.into(),
            frontmatter: FrontMatter {
                title: Some(title.into()),
                ..Default::default()
            },
            content_html: html.into(),
            toc: Vec::new(),
            summary_html: None,
        }
    }

    pub(crate) fn into_parsed(self) -> anyhow::Result<ParsedPage> {
        let route = &self.route_path;
        anyhow::ensure!(
            route.starts_with('/')
                && !route.contains("//")
                && !route.contains(['?', '#', '\\'])
                && !route.split('/').any(|p| matches!(p, "." | "..")),
            "Invalid virtual page route {route:?}; expected a site-local URL path"
        );
        crate::frontmatter::validate_frontmatter(&self.frontmatter, route)?;
        let name = route.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        let page_name = if name.is_empty() { "index" } else { name }.to_owned();
        Ok(ParsedPage {
            title: self
                .frontmatter
                .title
                .clone()
                .unwrap_or_else(|| page_name.clone()),
            description: self.frontmatter.description.clone().unwrap_or_default(),
            route: RouteMeta {
                route_path: self.route_path,
                relative_path: String::new(),
                absolute_path: None,
                page_name,
                version: None,
                locale: None,
            },
            content_html: self.content_html,
            markdown_source: None,
            embedded_files: Vec::new(),
            toc: self.toc,
            frontmatter: self.frontmatter,
            summary_html: self.summary_html,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::VirtualPage;

    #[test]
    fn virtual_content_validates_route_and_frontmatter() {
        for bad_route in [
            "local/path",
            "//example.org/path",
            "/one/../two",
            "/one?query",
        ] {
            let error = VirtualPage::new(bad_route, "Virtual", "")
                .into_parsed()
                .unwrap_err();
            assert!(error.to_string().contains(bad_route));
        }
        let mut page = VirtualPage::new("/blog/entry", "Entry", "");
        page.frontmatter.published_at = Some("not a date".into());
        let error = page.into_parsed().unwrap_err().to_string();
        assert!(error.contains("/blog/entry") && error.contains("published_at"));
    }
}
