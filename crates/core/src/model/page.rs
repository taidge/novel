//! Source routes and processed pages.

use serde::{Deserialize, Serialize};

use super::content::FrontMatter;
use super::navigation::{PageLink, VersionLink};

/// Route metadata for a documentation page
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteMeta {
    /// URL path, e.g. "/guide/intro"
    pub route_path: String,
    /// Absolute path to a filesystem source, absent for embedded and virtual pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absolute_path: Option<std::path::PathBuf>,
    /// Source key relative to this language/version content root, using forward slashes
    pub relative_path: String,
    /// Page name (file stem)
    pub page_name: String,
    /// Locale code for i18n (e.g. "en", "zh")
    #[serde(default)]
    pub locale: Option<String>,
    /// Version code for versioned docs (e.g. "v2", "next")
    #[serde(default)]
    pub version: Option<String>,
}

/// Table of contents entry
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TocItem {
    pub id: String,
    pub text: String,
    pub depth: u32,
}

/// Processed page data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageData {
    pub route: RouteMeta,
    pub title: String,
    pub description: String,
    pub content_html: String,
    /// Author-written Markdown captured before plugin transforms. Never serialized into templates.
    #[serde(skip)]
    pub markdown_source: Option<std::sync::Arc<str>>,
    pub toc: Vec<TocItem>,
    pub frontmatter: FrontMatter,
    /// Git last updated timestamp
    #[serde(default)]
    pub git_updated_at: Option<String>,
    /// Previous page in navigation order
    #[serde(default)]
    pub prev_page: Option<PageLink>,
    /// Next page in navigation order
    #[serde(default)]
    pub next_page: Option<PageLink>,
    /// Estimated reading time in minutes
    #[serde(default)]
    pub reading_time: Option<u32>,
    /// Word count of plain text content
    #[serde(default)]
    pub word_count: Option<u32>,
    /// Breadcrumb navigation trail
    #[serde(default)]
    pub breadcrumbs: Vec<PageLink>,
    /// HTML summary (first paragraph or split by <!-- more -->)
    #[serde(default)]
    pub summary_html: Option<String>,
    /// Collection name this page belongs to (e.g. "posts")
    #[serde(default)]
    pub collection: Option<String>,
    /// Resolved publish date
    #[serde(default)]
    pub published_at: Option<String>,
    /// Alternate language versions of this page, as `(locale_code, route_path)`
    /// tuples. Populated by the i18n pipeline when multiple locales share the
    /// same `relative_path`. Used by `base.html` to emit
    /// `<link rel="alternate" hreflang="...">` tags.
    #[serde(default)]
    pub translations: Vec<(String, String)>,
    /// Alternate documentation versions for the same `relative_path`.
    #[serde(default)]
    pub version_links: Vec<VersionLink>,
}
