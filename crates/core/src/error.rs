//! Structured error type for Novel operations.
#[derive(Debug, thiserror::Error)]
pub enum NovelError {
    #[error("Config: {0}")]
    Config(String),

    /// Template engine error (engine-agnostic — holds the rendered message
    /// from minijinja / tera / handlebars rather than a typed source).
    #[error("Template: {0}")]
    Template(String),

    #[allow(dead_code)]
    #[error("Markdown error in {file}: {message}")]
    Markdown { file: String, message: String },

    /// User data file failed to parse (e.g. `docs/data/authors.toml`).
    /// Used by [`crate::data::load_data`].
    #[error("Data file {file}: {message}")]
    Data { file: String, message: String },

    #[error("I/O: {source}")]
    Io { source: std::io::Error },

    #[error(
        "Plugin '{plugin}' at {stage:?} (locale={locale:?}, version={version:?}, key={source_key:?}): {source}"
    )]
    Plugin {
        plugin: String,
        stage: crate::plugin::PluginStage,
        locale: Option<String>,
        version: Option<String>,
        source_key: Option<String>,
        #[source]
        source: anyhow::Error,
    },

    #[allow(dead_code)]
    #[error("Build: {0}")]
    Build(String),
}

impl From<std::io::Error> for NovelError {
    fn from(source: std::io::Error) -> Self {
        Self::Io { source }
    }
}

pub type NovelResult<T> = Result<T, NovelError>;
