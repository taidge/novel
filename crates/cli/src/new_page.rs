use std::io::Write;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};
use tracing::info;

pub fn run_new_page(
    project_root: &Path,
    page_path: &str,
    layout: &str,
    locale: Option<&str>,
    version: Option<&str>,
    description: &str,
) -> Result<()> {
    let config = novel_core::config::SiteConfig::load(project_root)?;
    let docs_root = novel_core::project::docs_root(&config, project_root)?;
    let layout = validate_layout(layout)?;
    let relative_file_path = page_file_path(page_path)?;
    let (key, url) =
        novel_core::project::page_destination(&config, locale, version, &relative_file_path)?;
    let file_path = docs_root.join(key);

    let title = relative_file_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .context("Missing page title")?
        .replace('-', " ")
        .split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                None => String::new(),
                Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
            }
        })
        .collect::<Vec<_>>()
        .join(" ");

    let content = format!(
        "---\ntitle: {title_json}\ndescription: {description_json}\nlayout: {layout_json}\n---\n\n# {title}\n\nYour content here.\n",
        title_json = serde_json::to_string(&title)?,
        description_json = serde_json::to_string(description)?,
        layout_json = serde_json::to_string(layout)?,
        title = title,
    );

    if let Some(parent) = file_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::File::create_new(&file_path)
        .with_context(|| format!("Cannot create page {}", file_path.display()))?;
    file.write_all(content.as_bytes())?;
    info!("Created: {} ({url})", file_path.display());
    if description.is_empty() {
        info!("Add a description before running novel check.");
    }
    Ok(())
}

fn validate_layout(layout: &str) -> Result<&str> {
    match layout {
        "doc" | "page" | "blog" | "home" => Ok(layout),
        _ => anyhow::bail!("Invalid layout '{layout}'. Expected one of: doc, page, blog, home"),
    }
}

fn page_file_path(page_path: &str) -> Result<PathBuf> {
    if page_path.trim().is_empty()
        || page_path.ends_with('/')
        || page_path.ends_with('\\')
        || page_path.contains(['?', '#'])
        || page_path.chars().any(|ch| ch.is_control())
    {
        anyhow::bail!(
            "Page path must be a non-empty relative file path without query, fragment, control characters or a trailing slash"
        );
    }

    let candidate = format!("{page_path}.md");
    let mut out = PathBuf::new();
    let mut saw_normal_component = false;
    for component in Path::new(&candidate).components() {
        match component {
            Component::Normal(part) => {
                saw_normal_component = true;
                out.push(part);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                anyhow::bail!("Page path must stay inside the docs root: {page_path}");
            }
        }
    }

    if !saw_normal_component {
        anyhow::bail!("Page path must include a file name");
    }
    match out.file_name().and_then(|name| name.to_str()) {
        Some(".md") | None => anyhow::bail!("Page path must include a file name"),
        Some(_) => Ok(out),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use clap::Parser;
    use novel_core::Novel;

    use super::run_new_page;

    struct Project(PathBuf);

    impl Project {
        fn new() -> Self {
            static SEQ: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "novel-new-test-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Project {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn new_uses_scope_codes_and_emits_searchable_metadata() {
        let tmp = Project::new();
        let root = &tmp.0;
        fs::write(
            root.join("novel.toml"),
            r#"
base = "/book/"
[versions]
current = "latest"
[[versions.items]]
code = "latest"
dir = "current"
[[versions.items]]
code = "v1"
dir = "archive"
[i18n]
default_locale = "en"
[[i18n.locales]]
code = "en"
name = "English"
dir = "english"
[[i18n.locales]]
code = "zh"
name = "Chinese"
dir = "chinese"
"#,
        )
        .unwrap();
        for dir in [
            "current/english",
            "current/chinese",
            "archive/english",
            "archive/chinese",
        ] {
            let path = root.join("docs").join(dir);
            fs::create_dir_all(&path).unwrap();
            fs::write(path.join("index.md"), "---\ndescription: Home\n---\n# Home").unwrap();
        }
        let parsed = crate::Cli::try_parse_from([
            "novel",
            "new",
            "guide/old-page",
            "--version",
            "v1",
            "--locale",
            "zh",
            "--description",
            "Old \"docs\"",
        ])
        .unwrap();
        let crate::Commands::New {
            path,
            layout,
            locale,
            version,
            description,
        } = parsed.command
        else {
            panic!("expected new")
        };
        run_new_page(
            root,
            &path,
            &layout,
            locale.as_deref(),
            version.as_deref(),
            &description,
        )
        .unwrap();
        run_new_page(root, "guide/start", "doc", None, None, "Start").unwrap();
        assert!(root.join("docs/archive/chinese/guide/old-page.md").exists());
        assert!(root.join("docs/current/english/guide/start.md").exists());
        assert!(run_new_page(root, "guide/bad", "doc", Some("missing"), None, "Unknown").is_err());
        assert!(!root.join("docs/guide").exists());
        let site = crate::load_cli_site(root).unwrap().build().unwrap();
        let old = site.page("/v1/zh/guide/old-page").unwrap();
        assert_eq!(old.title, "Old Page");
        assert_eq!(old.description, "Old \"docs\"");
        assert!(site.page("/en/guide/start").is_some());
    }

    #[test]
    fn starter_accepts_a_new_page_and_exclusive_creation_keeps_the_winner() {
        let tmp = Project::new();
        crate::init::create_project(&tmp.0, "starter").unwrap();
        let root = tmp.0.join("starter");
        let create = || run_new_page(&root, "guide/extra", "doc", None, None, "An extra page");
        std::thread::scope(|scope| {
            let first = scope.spawn(create);
            let second = scope.spawn(create);
            assert_ne!(
                first.join().unwrap().is_ok(),
                second.join().unwrap().is_ok()
            );
        });
        crate::check::run_check(&root).unwrap();
        let path = root.join("docs/guide/extra.md");
        let bytes = fs::read(&path).unwrap();
        assert!(run_new_page(&root, "guide/extra", "blog", None, None, "Override").is_err());
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
}
