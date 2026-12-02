//! JSON records written to the browser search index.

use serde::{Deserialize, Serialize};

/// A section of content under a heading, used for section-level search
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchSection {
    pub heading: String,
    pub anchor: String,
    pub content: String,
}

/// Search index entry for client-side search
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchIndexEntry {
    pub route_path: String,
    pub title: String,
    pub description: String,
    pub headers: Vec<String>,
    pub content: String,
    #[serde(default)]
    pub sections: Vec<SearchSection>,
}
