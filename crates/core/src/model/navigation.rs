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
#[cfg_attr(not(all(test, feature = "engine")), derive(Clone))]
#[derive(Debug, Serialize, Deserialize)]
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
#[cfg_attr(not(all(test, feature = "engine")), derive(Clone))]
#[derive(Debug, Serialize, Deserialize)]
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

#[cfg(all(test, feature = "engine"))]
mod tests {
    use super::{NavItem, SidebarItem};
    use crate::{DirNovel, Novel};

    // Keep instrumentation out of the model's fields and production builds.
    // The builder dispatches navigation hooks on the calling thread.
    thread_local! {
        static COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    impl Clone for NavItem {
        fn clone(&self) -> Self {
            COPIES.set(COPIES.get() + 1);
            Self {
                text: self.text.clone(),
                url: self.url.clone(),
                active_match: self.active_match.clone(),
            }
        }
    }

    impl Clone for SidebarItem {
        fn clone(&self) -> Self {
            COPIES.set(COPIES.get() + 1);
            match self {
                Self::Link { text, url } => Self::Link {
                    text: text.clone(),
                    url: url.clone(),
                },
                Self::Group {
                    text,
                    collapsed,
                    items,
                } => Self::Group {
                    text: text.clone(),
                    collapsed: *collapsed,
                    items: items.clone(),
                },
                Self::Divider => Self::Divider,
            }
        }
    }

    #[test]
    fn standard_plugins_add_zero_navigation_copies() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("guide")).unwrap();
        std::fs::write(root.path().join("guide/start.md"), "# Start").unwrap();
        let count = |mut builder: DirNovel| {
            COPIES.set(0);
            let site = builder.build().unwrap();
            assert!(!site.nav().is_empty());
            assert!(!site.sidebar()["/guide"].is_empty());
            COPIES.get()
        };
        // Both builds retain the same default-scope navigation for the site.
        let baseline = count(DirNovel::new(root.path()));
        let standard = count(DirNovel::new(root.path()).with_standard_plugins());
        assert_eq!(standard, baseline);
    }
}
