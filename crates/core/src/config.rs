use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::navigation::{NavItem, SidebarItem};

/// Top-level site configuration, parsed from `novel.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SiteConfig {
    /// Site title
    pub title: String,
    /// Site description
    pub description: String,
    /// Documentation source directory (relative to project root)
    pub docs_dir: String,
    /// Path to logo image
    pub logo: Option<String>,
    /// Path to favicon
    pub icon: Option<String>,
    /// Default language
    pub lang: String,
    /// Output directory
    pub output_dir: String,
    /// Base URL path (e.g. "/" or "/docs/")
    pub base: String,
    /// Site URL for sitemap/RSS (for example, <https://example.com>).
    pub site_url: Option<String>,
    /// Theme configuration
    pub theme: ThemeConfig,
    /// Markdown configuration
    #[serde(default)]
    pub markdown: MarkdownConfig,
    /// Per-plugin configuration (keyed by plugin name)
    #[serde(default)]
    pub plugins: HashMap<String, serde_json::Value>,
    /// Global redirects: old path -> new path
    #[serde(default)]
    pub redirects: HashMap<String, String>,
    /// Enable asset fingerprinting (content hash in CSS/JS filenames)
    #[serde(default)]
    pub asset_fingerprint: bool,
    /// Built-in theme engine ("minijinja"). A host renderer may override it.
    #[serde(default = "default_template_engine")]
    pub template_engine: String,
    /// Internationalization configuration
    #[serde(default)]
    pub i18n: Option<I18nConfig>,
    /// Documentation versioning configuration
    #[serde(default)]
    pub versions: Option<VersioningConfig>,
    /// Per-page Markdown mirror output
    #[serde(default)]
    pub markdown_mirror: MarkdownMirrorConfig,
    /// Progressive Web App / offline support
    #[serde(default)]
    pub pwa: PwaConfig,
    /// Static page feedback widget
    #[serde(default)]
    pub feedback: FeedbackConfig,
    /// General content / collection behaviour
    #[serde(default)]
    pub content: ContentConfig,
    /// Taxonomies (e.g. tags, categories)
    #[serde(default)]
    pub taxonomies: HashMap<String, TaxonomyConfig>,
    /// Pagination defaults
    #[serde(default)]
    pub pagination: PaginationConfig,
    /// Sass / SCSS compilation (requires `sass` feature)
    #[serde(default)]
    pub sass: SassConfig,
    /// Image processing (requires `images` feature)
    #[serde(default)]
    pub images: ImagesConfig,
}

/// Sass entry/output mapping. Paths are relative to the project root.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SassConfig {
    /// List of (input, output) pairs, e.g. `[["assets/scss/main.scss", "assets/css/main.css"]]`
    pub entries: Vec<Vec<String>>,
    /// Additional load paths (project-relative).
    pub load_paths: Vec<String>,
}

impl SassConfig {
    pub fn validate(&self) -> anyhow::Result<()> {
        for (index, entry) in self.entries.iter().enumerate() {
            anyhow::ensure!(
                entry.len() == 2 && entry.iter().all(|part| !part.trim().is_empty()),
                "sass.entries[{index}] must be a pair of non-empty input and output paths"
            );
        }
        Ok(())
    }
}

/// Image processing config.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ImagesConfig {
    /// Resize widths to generate, e.g. [400, 800, 1600]. Empty = disabled.
    pub sizes: Vec<u32>,
}

/// General content config (drafts, future, summary separator).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ContentConfig {
    pub drafts: bool,
    pub future: bool,
    pub summary_separator: String,
}

impl Default for ContentConfig {
    fn default() -> Self {
        Self {
            drafts: false,
            future: false,
            summary_separator: "<!-- more -->".to_string(),
        }
    }
}

/// Taxonomy configuration (e.g. tags, categories).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TaxonomyConfig {
    /// Permalink template, supports `{slug}`. Default `/<key>/{slug}/`.
    pub permalink: Option<String>,
    pub per_page: Option<usize>,
}

/// Pagination configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PaginationConfig {
    /// Path segment used for paginated subpages, e.g. "page" -> /posts/page/2/
    pub page_path: String,
    /// Whether the first page is at the collection root (rather than /page/1/).
    pub first_page_in_root: bool,
}

impl Default for PaginationConfig {
    fn default() -> Self {
        Self {
            page_path: "page".to_string(),
            first_page_in_root: true,
        }
    }
}

impl Default for SiteConfig {
    fn default() -> Self {
        Self {
            title: "Novel".to_string(),
            description: "A static documentation site generator".to_string(),
            docs_dir: "docs".to_string(),
            logo: None,
            icon: None,
            lang: "en".to_string(),
            output_dir: "dist".to_string(),
            base: "/".to_string(),
            site_url: None,
            theme: ThemeConfig::default(),
            markdown: MarkdownConfig::default(),
            plugins: HashMap::new(),
            redirects: HashMap::new(),
            asset_fingerprint: false,
            template_engine: default_template_engine(),
            i18n: None,
            versions: None,
            markdown_mirror: MarkdownMirrorConfig::default(),
            pwa: PwaConfig::default(),
            feedback: FeedbackConfig::default(),
            content: ContentConfig::default(),
            taxonomies: HashMap::new(),
            pagination: PaginationConfig::default(),
            sass: SassConfig::default(),
            images: ImagesConfig::default(),
        }
    }
}

impl SiteConfig {
    /// Load configuration from `novel.toml`.
    ///
    /// Falls back to defaults when neither file is present.
    pub fn load(project_root: &Path) -> anyhow::Result<Self> {
        let toml_path = project_root.join("novel.toml");

        if toml_path.exists() {
            let content = std::fs::read_to_string(&toml_path)?;
            Self::from_toml(&content).map_err(|e| anyhow::anyhow!("{}: {e}", toml_path.display()))
        } else {
            Ok(Self::default())
        }
    }

    /// Check input shapes for both TOML and programmatic builders.
    pub fn validate_assets(&self) -> anyhow::Result<()> {
        self.sass.validate()?;
        anyhow::ensure!(
            !self.images.sizes.contains(&0),
            "images.sizes must contain positive widths"
        );
        Ok(())
    }

    /// Parse from a TOML string.
    pub fn from_toml(content: &str) -> anyhow::Result<Self> {
        let config: SiteConfig = toml::from_str(content)?;
        config.validate_assets()?;
        Ok(config)
    }

    /// Returns the config file path that exists in the project root, if any.
    pub fn config_path(project_root: &Path) -> Option<PathBuf> {
        let toml = project_root.join("novel.toml");
        if toml.exists() {
            return Some(toml);
        }
        None
    }
}

/// Markdown processing configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MarkdownConfig {
    /// Show line numbers on code blocks by default
    pub show_line_numbers: bool,
    /// Wrap long code lines by default
    pub default_wrap_code: bool,
    /// Check for dead internal links during build
    pub check_dead_links: bool,
    /// Enable math rendering (KaTeX)
    #[serde(default)]
    pub math: bool,
    /// Enable mermaid diagrams
    #[serde(default)]
    pub mermaid: bool,
    /// Syntax highlighting theme name (default: "base16-ocean.dark")
    #[serde(default = "default_syntax_theme")]
    pub syntax_theme: String,
}

fn default_template_engine() -> String {
    "minijinja".to_string()
}

fn default_syntax_theme() -> String {
    "base16-ocean.dark".to_string()
}

impl Default for MarkdownConfig {
    fn default() -> Self {
        Self {
            show_line_numbers: false,
            default_wrap_code: false,
            check_dead_links: false,
            math: false,
            mermaid: false,
            syntax_theme: default_syntax_theme(),
        }
    }
}

/// Theme configuration
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThemeConfig {
    /// Enable dark mode toggle
    pub dark_mode: bool,
    /// Navigation items (if empty, auto-generated from directory structure)
    pub nav: Vec<NavItem>,
    /// Sidebar configuration per path prefix
    /// Key is a path prefix like "/guide", value is list of sidebar items
    pub sidebar: HashMap<String, Vec<SidebarItem>>,
    /// Social links shown in navbar
    pub social_links: Vec<SocialLink>,
    /// Footer text (HTML allowed)
    pub footer: Option<String>,
    /// "Edit this page" URL prefix, for example <https://github.com/user/repo/edit/main/docs/>.
    pub edit_url: Option<String>,
    /// Custom text for edit action (default: "Edit this page")
    pub edit_text: Option<String>,
    /// Show Git last-updated time
    pub show_git_updated_at: bool,
    /// Custom text for Git last-updated timestamp (default: "Last updated")
    pub git_updated_text: Option<String>,
    /// Announcement banner
    pub banner: Option<BannerConfig>,
    /// Source code repository URL in navbar
    pub source_url: Option<String>,
    /// CSS variable overrides (key = CSS variable name without --, value = CSS value)
    #[serde(default)]
    pub colors: HashMap<String, String>,
    /// Path to a custom CSS file (relative to project root)
    pub custom_css: Option<String>,
    /// Theme pack: local directory containing override templates (and
    /// optionally assets). Searched after project `templates/` and before
    /// the embedded defaults.
    pub pack: Option<String>,
    /// Custom 404 page title
    pub not_found_title: Option<String>,
    /// Custom 404 page message
    pub not_found_message: Option<String>,
}

/// Documentation versioning configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VersioningConfig {
    /// Version code that should keep the canonical, unprefixed routes unless
    /// that version explicitly sets `path`.
    pub current: String,
    /// Version entries, ordered as they should appear in the selector.
    pub items: Vec<VersionConfig>,
}

impl Default for VersioningConfig {
    fn default() -> Self {
        Self {
            current: "current".to_string(),
            items: Vec::new(),
        }
    }
}

/// Single documentation version.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VersionConfig {
    /// Stable version code, e.g. "v2" or "next".
    pub code: String,
    /// Label shown in the version selector. Defaults to `code`.
    pub label: String,
    /// Directory under the docs root containing this version.
    pub dir: String,
    /// Optional route prefix. Defaults to no prefix for `current`, otherwise
    /// `/<code>`.
    pub path: Option<String>,
}

/// Per-page Markdown mirror output.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MarkdownMirrorConfig {
    pub enabled: bool,
    pub strip_frontmatter: bool,
}

impl Default for MarkdownMirrorConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            strip_frontmatter: true,
        }
    }
}

/// Progressive Web App / offline support.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PwaConfig {
    pub enabled: bool,
    pub name: Option<String>,
    pub short_name: Option<String>,
    pub theme_color: String,
    pub background_color: String,
    pub display: String,
    pub cache_search_index: bool,
}

impl Default for PwaConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            name: None,
            short_name: None,
            theme_color: "#3b82f6".to_string(),
            background_color: "#ffffff".to_string(),
            display: "standalone".to_string(),
            cache_search_index: true,
        }
    }
}

/// Static page feedback widget configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FeedbackConfig {
    pub enabled: bool,
    pub question: String,
    pub positive_text: String,
    pub negative_text: String,
    pub thanks_text: String,
    pub positive_url: Option<String>,
    pub negative_url: Option<String>,
}

impl Default for FeedbackConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            question: "Was this page helpful?".to_string(),
            positive_text: "Yes".to_string(),
            negative_text: "No".to_string(),
            thanks_text: "Thanks for the feedback.".to_string(),
            positive_url: None,
            negative_url: None,
        }
    }
}

/// Internationalization configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct I18nConfig {
    pub default_locale: String,
    pub locales: Vec<LocaleConfig>,
}

/// Configuration for a single locale
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocaleConfig {
    pub code: String,
    pub name: String,
    pub dir: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub theme: Option<LocaleThemeOverrides>,
}

/// Per-locale theme overrides
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LocaleThemeOverrides {
    pub nav: Option<Vec<NavItem>>,
    pub sidebar: Option<HashMap<String, Vec<SidebarItem>>>,
    pub footer: Option<String>,
    pub edit_text: Option<String>,
    pub git_updated_text: Option<String>,
}

/// Social link
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SocialLink {
    pub icon: String,
    pub url: String,
}

/// Banner configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BannerConfig {
    pub text: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default = "default_true")]
    pub dismissible: bool,
}

fn default_true() -> bool {
    true
}
