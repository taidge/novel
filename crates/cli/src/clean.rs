use std::path::Path;

use anyhow::Result;
use tracing::info;

pub fn run_clean(project_root: &Path) -> Result<()> {
    let config = novel_core::config::SiteConfig::load(project_root)?;
    let output_dir = config.output_dir_checked(project_root)?;

    novel_core::clean_output(&config, project_root)?;
    info!("Cleaned output directory: {}", output_dir.display());

    Ok(())
}
