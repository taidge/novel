//! Collection discovery & filtering for general SSG mode.
//!
//! A "collection" is a top-level directory under the docs root that contains a
//! `_collection.toml` marker file. Pages inside that directory are grouped,
//! filterable (drafts/future/expiry), sortable, and can be paginated into a
//! list page.

use std::collections::HashMap;

use crate::error::{NovelError, NovelResult};
use crate::model::content::{CollectionConfig, CollectionSortKey, SortOrder};
use crate::model::page::PageData;
use crate::source::DocsSource;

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
    source: &DocsSource<'_>,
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

/// Find the collection owning a local content route, including routes supplied by plugins.
pub(crate) fn collection_for_page<'a>(
    route: &str,
    collections: &'a HashMap<String, Collection>,
) -> Option<(&'a String, &'a Collection)> {
    let (directory, _) = route.trim_start_matches('/').split_once('/')?;
    collections.get_key_value(directory)
}

/// Apply the publication policy to frontmatter using one clock for this build scope.
pub(crate) fn is_published(
    metadata: &crate::model::content::FrontMatter,
    policy: &crate::config::ContentConfig,
    now: time::OffsetDateTime,
) -> bool {
    let published = metadata
        .published_at
        .as_deref()
        .and_then(crate::dates::timestamp);
    let expires = metadata
        .expires_at
        .as_deref()
        .and_then(crate::dates::timestamp);
    (policy.drafts || !metadata.draft)
        && (policy.future || published.is_none_or(|date| date <= now))
        && expires.is_none_or(|date| date > now)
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
