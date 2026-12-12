//! Asset pipeline: sass compilation and image processing.
//!
//! A configured pipeline requires its matching Cargo feature and a filesystem project.

pub mod images;
pub mod sass;

use std::path::Path;

use crate::source::{DirSource, Input};

pub(crate) struct StaticAsset {
    pub file_path: String,
    pub route: String,
    pub data: Vec<u8>,
}

/// Retain final asset bytes with the generation. Both link validation and
/// publication see the exact same set, even if the source tree later changes.
pub(crate) fn capture(
    source: &dyn Input,
    project_root: Option<&Path>,
    config: &crate::config::SiteConfig,
    routes: Vec<(String, String)>,
) -> anyhow::Result<Vec<StaticAsset>> {
    let mut files = Vec::with_capacity(routes.len());
    for (file_path, route) in routes {
        files.push(StaticAsset {
            data: source.read_bytes(&file_path)?,
            file_path,
            route,
        });
    }
    if let (Some(project), Some(docs)) = (project_root, source.root())
        && (!config.sass.entries.is_empty() || !config.images.sizes.is_empty())
    {
        let tmp = tempfile::tempdir()?;
        sass::compile(&config.sass, project, tmp.path())?;
        images::process(&config.images, docs, tmp.path())?;
        let generated = DirSource(tmp.path().to_owned());
        for route in generated.list_files()? {
            files.push(StaticAsset {
                data: generated.read_bytes(&route)?,
                file_path: format!("generated asset {route}"),
                route,
            });
        }
    }
    Ok(files)
}
