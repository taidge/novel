//! Collection discovery & filtering for general SSG mode.
//!
//! A "collection" is a top-level directory under the docs root that contains a
//! `_collection.toml` marker file. Pages inside that directory are grouped,
//! filterable (drafts/future/expiry), sortable, and can be paginated into a
//! list page.

use std::collections::HashMap;

use novel_shared::PageData;
use serde::{Deserialize, Serialize};

use crate::error::{NovelError, NovelResult};
use crate::source::DocsSource;

/// Per-collection configuration loaded from `<collection>/_collection.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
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

/// Discovered collection metadata. Keyed in the owning `HashMap` by the
/// top-level directory name, which is why the name doesn't live here.
#[derive(Debug, Clone)]
pub struct Collection {
    pub config: CollectionConfig,
}

/// Discover collections in the docs root by scanning for `_collection.toml`
/// files at depth 1.
///
/// A malformed `_collection.toml` is a hard data error.
pub fn discover_collections(
    source: &dyn DocsSource,
    files: &[String],
) -> NovelResult<HashMap<String, Collection>> {
    let mut collections = HashMap::new();
    for file in files {
        if let Some(name) = file.strip_suffix("/_collection.toml")
            && !name.contains('/')
        {
            let raw = source.read_to_string(file)?;
            let config = toml::from_str(&raw).map_err(|e: toml::de::Error| NovelError::Data {
                file: file.clone(),
                message: e.to_string(),
            })?;
            collections.insert(name.to_string(), Collection { config });
        }
    }
    Ok(collections)
}

/// Returns the collection name a page belongs to (top-level directory of its
/// relative path), if that directory is a registered collection.
pub fn collection_for_page(
    relative_path: &str,
    collections: &HashMap<String, Collection>,
) -> Option<String> {
    let segments: Vec<&str> = relative_path.split('/').collect();
    if segments.len() < 2 {
        return None;
    }
    let top = segments[0];
    if collections.contains_key(top) {
        Some(top.to_string())
    } else {
        None
    }
}

/// Select published content at a specific instant (date-only values use UTC).
pub fn filter_pages(
    pages: Vec<PageData>,
    include_drafts: bool,
    include_future: bool,
    now: time::OffsetDateTime,
) -> Vec<PageData> {
    pages
        .into_iter()
        .filter(|page| {
            let published = page
                .published_at
                .as_deref()
                .and_then(crate::dates::timestamp);
            let expires = page
                .frontmatter
                .expires_at
                .as_deref()
                .and_then(crate::dates::timestamp);
            (include_drafts || !page.frontmatter.draft)
                && (include_future || published.is_none_or(|date| date <= now))
                && expires.is_none_or(|date| date > now)
        })
        .collect()
}

/// Sort pages within a collection according to its config.
pub fn sort_collection_entries(entries: &mut [&PageData], cfg: &CollectionConfig) {
    let order_desc = matches!(cfg.order, SortOrder::Desc);
    match cfg.sort_by {
        CollectionSortKey::Weight => entries.sort_by(|a, b| {
            let aw = a.frontmatter.weight.unwrap_or(i64::MAX);
            let bw = b.frontmatter.weight.unwrap_or(i64::MAX);
            if order_desc { bw.cmp(&aw) } else { aw.cmp(&bw) }
        }),
        CollectionSortKey::Title => entries.sort_by(|a, b| {
            if order_desc {
                b.title.cmp(&a.title)
            } else {
                a.title.cmp(&b.title)
            }
        }),
        CollectionSortKey::PublishedAt => entries.sort_by(|a, b| {
            let ad = a.published_at.as_deref().and_then(crate::dates::timestamp);
            let bd = b.published_at.as_deref().and_then(crate::dates::timestamp);
            if order_desc { bd.cmp(&ad) } else { ad.cmp(&bd) }
        }),
    }
}
