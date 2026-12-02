use std::path::Path;

use anyhow::Result;
use tracing::info;

pub fn run_clean(project_root: &Path) -> Result<()> {
    let config = novel_core::config::SiteConfig::load(project_root)?;
    let output_dir = novel_core::project::output_dir(&config, project_root)?;

    novel_core::clean_output(&config, project_root)?;
    info!("Cleaned output directory: {}", output_dir.display());

    Ok(())
}
