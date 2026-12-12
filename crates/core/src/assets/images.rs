//! Image processing: resize source images under the docs root into multiple
//! widths and write them to the output directory under `_resized/`.
//!
//! Gated behind the `images` cargo feature.

use std::path::Path;

use anyhow::Result;

use crate::config::ImagesConfig;

pub(crate) type ImageVariants = std::collections::BTreeMap<String, Vec<(u32, String)>>;

/// The template helper and the encoder must agree on names and available widths.
#[cfg(feature = "images")]
pub(crate) fn variants(cfg: &ImagesConfig, docs_root: &Path) -> Result<ImageVariants> {
    use anyhow::Context;

    let mut images = ImageVariants::new();
    if cfg.sizes.is_empty() {
        return Ok(images);
    }
    let widths: std::collections::BTreeSet<_> = cfg.sizes.iter().copied().collect();
    anyhow::ensure!(
        !widths.contains(&0),
        "images.sizes must contain positive widths"
    );
    for entry in walkdir::WalkDir::new(docs_root) {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let ext = ext.to_ascii_lowercase();
        if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
            continue;
        }
        let (original_width, _) = image::image_dimensions(path)
            .with_context(|| format!("cannot read image {}", path.display()))?;
        let relative = path.strip_prefix(docs_root)?;
        let source = relative.to_str().context("invalid image path")?;
        // Do not reinterpret a literal Unix backslash as a directory separator.
        #[cfg(unix)]
        anyhow::ensure!(!source.contains('\\'), "invalid image path {source}");
        let stem = relative
            .file_stem()
            .and_then(|s| s.to_str())
            .context("invalid image name")?;
        let mut rows = Vec::new();
        for &width in widths.range(..original_width) {
            let output = Path::new("_resized")
                .join(relative.with_file_name(format!("{stem}-{width}.{ext}")));
            rows.push((width, output.to_string_lossy().replace('\\', "/")));
        }
        if !rows.is_empty() {
            images.insert(source.replace('\\', "/"), rows);
        }
    }
    Ok(images)
}

#[cfg(feature = "images")]
pub fn process(cfg: &ImagesConfig, docs_root: &Path, output_dir: &Path) -> Result<()> {
    use anyhow::Context;

    for (source, variants) in variants(cfg, docs_root)? {
        let img = image::open(docs_root.join(&source))
            .with_context(|| format!("cannot decode image {source}"))?;
        for (width, output) in variants {
            let height =
                (u64::from(img.height()) * u64::from(width) / u64::from(img.width())).max(1) as u32;
            let resized = img.resize_exact(width, height, image::imageops::FilterType::Lanczos3);
            let out_path = output_dir.join(output);
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut file = std::io::BufWriter::new(crate::util::create_output(&out_path, &source)?);
            resized.write_to(&mut file, image::ImageFormat::from_path(&out_path)?)?;
            std::io::Write::flush(&mut file)?;
        }
    }
    Ok(())
}

#[cfg(not(feature = "images"))]
pub(crate) fn variants(cfg: &ImagesConfig, _docs_root: &Path) -> Result<ImageVariants> {
    anyhow::ensure!(
        cfg.sizes.is_empty(),
        "images.sizes requires the images feature"
    );
    Ok(ImageVariants::new())
}

#[cfg(not(feature = "images"))]
pub fn process(cfg: &ImagesConfig, docs_root: &Path, _output_dir: &Path) -> Result<()> {
    variants(cfg, docs_root).map(|_| ())
}
