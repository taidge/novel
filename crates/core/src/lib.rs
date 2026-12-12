//! Static documentation sites for Rust applications.
//!
//! The default `engine` feature enables site builders, rendering and plugins.
//! Disable default features to use only configuration, project paths and data models.
pub mod config;
pub mod model;
pub mod project;

#[cfg(feature = "engine")]
pub mod assets;
#[cfg(feature = "engine")]
pub mod data;
#[cfg(feature = "engine")]
pub mod error;
#[cfg(feature = "engine")]
pub mod markdown;
#[cfg(feature = "engine")]
pub mod plugin;
#[cfg(feature = "engine")]
pub mod plugins;
#[cfg(feature = "salvo")]
pub mod serve;
#[cfg(feature = "engine")]
pub mod template;

#[cfg(feature = "engine")]
mod build_summary;
#[cfg(feature = "engine")]
mod builder;
#[cfg(feature = "engine")]
mod content;
#[cfg(feature = "engine")]
mod dates;
#[cfg(feature = "engine")]
mod frontmatter;
#[cfg(feature = "engine")]
mod fs_retry;
#[cfg(feature = "engine")]
mod git_dates;
#[cfg(feature = "engine")]
mod pagination;
#[cfg(feature = "engine")]
mod post_process;
#[cfg(feature = "engine")]
mod routing;
#[cfg(feature = "engine")]
mod scope;
#[cfg(feature = "engine")]
mod search;
#[cfg(feature = "engine")]
mod sidebar;
#[cfg(feature = "engine")]
mod site;
#[cfg(feature = "engine")]
mod source;
#[cfg(feature = "engine")]
mod taxonomy;
#[cfg(feature = "engine")]
mod typst_processor;
#[cfg(feature = "engine")]
mod util;

#[cfg(feature = "engine")]
pub use post_process::{ListPage, TermsPage};
#[cfg(feature = "engine")]
pub use site::{
    BuiltSite, CSS_CONTENT, DirNovel, EmbedNovel, JS_CONTENT, Novel, PublicationPlan, SiteBuilder,
    SitePage, clean_output,
};
