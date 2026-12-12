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
pub(crate) fn register_standard(registry: &mut crate::plugin::PluginRegistry) {
    registry.register(|| SitemapPlugin);
    registry.register(|| FeedPlugin);
    registry.register(|| SearchIndexPlugin);
    registry.register(|| LlmsTxtPlugin);
    registry.register(|| MarkdownMirrorPlugin);
    registry.register(|| PwaPlugin);
    registry.register(|| RobotsPlugin);
    registry.register(|| RedirectsPlugin);
}
