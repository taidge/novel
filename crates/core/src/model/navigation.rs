//! Navigation, sidebar, and related-page links.

use serde::{Deserialize, Serialize};

/// Link to a page (for prev/next navigation)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageLink {
    pub title: String,
    pub url: String,
}

/// Link to the same page in another documentation version.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionLink {
    pub code: String,
    pub label: String,
    pub url: String,
    pub current: bool,
}

/// Sidebar item - can be a link, group, or divider
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum SidebarItem {
    Link {
        text: String,
        url: String,
    },
    Group {
        text: String,
        #[serde(default)]
        collapsed: bool,
        items: Vec<SidebarItem>,
    },
    Divider,
}

/// Navigation bar item
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NavItem {
    pub text: String,
    pub url: String,
    #[serde(default)]
    pub active_match: Option<String>,
}

/// Author-supplied entry in a directory’s `_meta.json` navigation file.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum MetaEntry {
    /// Simple string: just a filename (without extension)
    Simple(String),
    /// Object with text and optional URL
    Object {
        text: String,
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        collapsed: Option<bool>,
        #[serde(default)]
        items: Option<Vec<MetaEntry>>,
    },
}
