//! # Intro to Novel — library example
//!
//! This example shows how to use `novel-core` as a library to build a
//! documentation site from an existing `docs/` directory. As a meta twist,
//! the site it builds *is* the Novel project's own documentation.
//!
//! Run it from the workspace root:
//!
//! ```bash
//! cargo run -p intro-novel
//! ```
//!
//! The generated site will be written to `examples/intro-novel/dist/`.

use std::path::{Path, PathBuf};

use anyhow::Result;
use novel_core::{DirNovel, Novel};

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    // Resolve paths relative to the workspace root so the example works no
    // matter where `cargo run` is invoked from.
    let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dist");
    build_docs(&workspace_root, &out_dir)
}

fn build_docs(workspace_root: &Path, out_dir: &Path) -> Result<()> {
    // Load the project's locales, collections and taxonomies before overriding
    // the few options that are specific to this example.
    let site = DirNovel::load(workspace_root)?
        .site_url("https://novel.rs")
        .with_theme(|t| {
            t.dark_mode = true;
            t.footer = Some("Built with Novel — library example".into());
            t.show_git_updated_at = true;
        })
        .with_standard_plugins()
        .build()?;

    // The root is a language redirect. Render a real home page in memory.
    let home = site
        .page("/en/")
        .ok_or_else(|| anyhow::anyhow!("Missing English home page"))?;
    let html = site.render_page(home)?;
    tracing::info!("Rendered {} in memory ({} bytes)", home.title, html.len());
    let broken = site.dead_links();
    anyhow::ensure!(broken.is_empty(), "Broken links: {}", broken.join(", "));
    site.write_to(out_dir)?;
    tracing::info!(
        "Wrote {} content pages to {}",
        site.pages().len(),
        out_dir.display()
    );
    Ok(())
}

#[test]
fn publishes_both_locales_and_their_paginated_collections() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let temp = tempfile::tempdir()?;
    let out = temp.path().join("site");
    build_docs(&root, &out)?;
    assert!(out.join("index.html").is_file());
    for code in ["en", "zh"] {
        let home = std::fs::read_to_string(out.join(code).join("index.html"))?;
        assert!(home.contains(&format!("lang=\"{code}\"")));
        assert!(out.join(code).join("posts/page/2/index.html").is_file());
    }
    Ok(())
}
