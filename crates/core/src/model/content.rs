//! Content metadata supplied in page front matter and collection configuration.

use serde::{Deserialize, Serialize};

/// Frontmatter metadata parsed from YAML header
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrontMatter {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Layout template: "doc" (default), "page", "blog", "home", or custom
    #[serde(default)]
    pub layout: Option<String>,
    #[serde(default)]
    pub sidebar: Option<bool>,
    #[serde(default)]
    pub navbar: Option<bool>,
    #[serde(default)]
    pub outline: Option<bool>,
    #[serde(default)]
    pub hero: Option<Hero>,
    #[serde(default)]
    pub features: Option<Vec<Feature>>,
    /// Custom head tags for this page
    #[serde(default)]
    pub head: Option<Vec<HeadTag>>,
    /// Open Graph image URL
    #[serde(default)]
    pub og_image: Option<String>,
    /// Canonical URL override
    #[serde(default)]
    pub canonical: Option<String>,
    /// Exclude from search engines (emits `<meta name="robots" content="noindex,nofollow">`
    /// and omits the page from the generated sitemap).
    #[serde(default)]
    pub noindex: bool,
    /// Alternative URLs that redirect here
    #[serde(default)]
    pub aliases: Vec<String>,
    /// This page redirects to another URL
    #[serde(default)]
    pub redirect: Option<String>,

    // -- General SSG fields --
    /// Publish date (YYYY-MM-DD or RFC3339)
    #[serde(default)]
    pub published_at: Option<String>,
    /// Last updated date
    #[serde(default)]
    pub updated_at: Option<String>,
    /// Mark as draft (excluded from build unless --drafts)
    #[serde(default)]
    pub draft: bool,
    /// Sort weight inside collections (smaller = earlier)
    #[serde(default)]
    pub weight: Option<i64>,
    /// Manual summary (overrides <!-- more --> extraction)
    #[serde(default)]
    pub summary: Option<String>,
    /// Taxonomy terms by configured taxonomy key.
    #[serde(default)]
    pub taxonomies: std::collections::HashMap<String, Vec<String>>,
    /// Explicit extension fields for themes and plugins.
    #[serde(default)]
    pub extra: std::collections::HashMap<String, serde_json::Value>,
    /// Series identifier
    #[serde(default)]
    pub series: Option<String>,
    /// Authors
    #[serde(default)]
    pub authors: Vec<String>,
    /// Expiry date — page excluded after this date unless --future
    #[serde(default)]
    pub expires_at: Option<String>,
}

/// Custom HTML head tag
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeadTag {
    pub tag: String,
    #[serde(default)]
    pub attrs: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub content: Option<String>,
}

/// Hero section for home page
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hero {
    pub name: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub tagline: Option<String>,
    #[serde(default)]
    pub actions: Option<Vec<HeroAction>>,
    #[serde(default)]
    pub image: Option<HeroImage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeroAction {
    pub text: String,
    pub url: String,
    #[serde(default)]
    pub theme: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeroImage {
    pub src: String,
    #[serde(default)]
    pub alt: Option<String>,
}

/// Feature item for home page
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feature {
    pub title: String,
    pub details: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

/// Per-collection configuration loaded from `<collection>/_collection.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CollectionConfig {
    /// Default layout for entries (e.g. "blog", "page")
    pub layout: String,
    /// Layout for the list (index) page
    pub list_layout: String,
    /// Sort key for entries.
    pub sort_by: CollectionSortKey,
    /// Sort direction for entries.
    pub order: SortOrder,
    /// Items per page. `None` means no pagination.
    pub per_page: Option<usize>,
    /// Whether this collection is published in the build
    pub publish: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionSortKey {
    PublishedAt,
    Weight,
    Title,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortOrder {
    Asc,
    Desc,
}

impl Default for CollectionConfig {
    fn default() -> Self {
        Self {
            layout: "blog".to_string(),
            list_layout: "list".to_string(),
            sort_by: CollectionSortKey::PublishedAt,
            order: SortOrder::Desc,
            per_page: None,
            publish: true,
        }
    }
}
