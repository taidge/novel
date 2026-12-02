pub mod code_group;
pub mod feed;
pub mod llms_txt;
pub mod markdown_mirror;
pub mod pwa;
pub mod redirects;
pub mod robots;
pub mod search_index;
pub mod sitemap;

pub use code_group::CodeGroupPlugin;
pub use feed::FeedPlugin;
pub use llms_txt::LlmsTxtPlugin;
pub use markdown_mirror::MarkdownMirrorPlugin;
pub use pwa::PwaPlugin;
pub use redirects::RedirectsPlugin;
pub use robots::RobotsPlugin;
pub use search_index::SearchIndexPlugin;
pub use sitemap::SitemapPlugin;

/// Output plugins enabled by the CLI. Builders register these only on request.
pub(crate) fn standard_plugins() -> [Box<dyn crate::plugin::Plugin>; 8] {
    [
        Box::new(SitemapPlugin),
        Box::new(FeedPlugin),
        Box::new(SearchIndexPlugin),
        Box::new(LlmsTxtPlugin),
        Box::new(MarkdownMirrorPlugin),
        Box::new(PwaPlugin),
        Box::new(RobotsPlugin),
        Box::new(RedirectsPlugin),
    ]
}
