//! Sass/SCSS compilation via the `grass` crate (pure Rust).

use std::path::Path;

use anyhow::Result;

use crate::config::SassConfig;

/// Compile every entry in the config and write the resulting CSS to
/// `output_dir/<output>`. The input path is resolved against `project_root`.
///
/// Configured entries require the Sass feature.
#[cfg(feature = "sass")]
pub fn compile(cfg: &SassConfig, project_root: &Path, output_dir: &Path) -> Result<()> {
    if cfg.entries.is_empty() {
        return Ok(());
    }
    cfg.validate()?;
    let load_paths: Vec<std::path::PathBuf> = cfg
        .load_paths
        .iter()
        .map(|p| crate::util::safe_join_relative(project_root, Path::new(p)))
        .collect::<std::io::Result<_>>()?;
    let opts = grass::Options::default().load_paths(&load_paths);

    for entry in &cfg.entries {
        let input_rel = entry[0].as_str();
        let output_rel = entry[1].as_str();
        let input_path = crate::util::safe_join_relative(project_root, Path::new(input_rel))?;
        let css = grass::from_path(&input_path, &opts)?;
        let output_path = crate::util::safe_join_relative(output_dir, Path::new(output_rel))?;
        if let Some(parent) = output_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        crate::util::write_output(&output_path, css, input_rel)?;
        tracing::info!("Compiled SCSS: {} -> {}", input_rel, output_rel);
    }
    Ok(())
}

#[cfg(not(feature = "sass"))]
pub fn compile(cfg: &SassConfig, _project_root: &Path, _output_dir: &Path) -> Result<()> {
    if !cfg.entries.is_empty() {
        anyhow::bail!("sass.entries requires the sass feature");
    }
    Ok(())
}
