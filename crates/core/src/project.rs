//! Resolve project directories and protect published output and its transaction state.

use std::path::{Component, Path, PathBuf};

use crate::config::SiteConfig;

/// Resolve the configured source directory against the project root.
pub fn docs_root(config: &SiteConfig, project_root: &Path) -> anyhow::Result<PathBuf> {
    resolve_project_relative_path(project_root, &config.docs_dir, "docs_dir")
}

/// Select a content directory relative to the docs root. Omitted selectors
/// use the configured default locale and current documentation version.
#[cfg(feature = "engine")]
pub fn scope_dir(
    config: &SiteConfig,
    locale: Option<&str>,
    version: Option<&str>,
) -> anyhow::Result<PathBuf> {
    Ok(select_scope(config, locale, version)?.root)
}

/// Resolve a scope-relative page key to its docs-relative input path and
/// deployed URL. The selectors are language and version codes, not folders.
#[cfg(feature = "engine")]
pub fn page_destination(
    config: &SiteConfig,
    locale: Option<&str>,
    version: Option<&str>,
    key: &Path,
) -> anyhow::Result<(PathBuf, String)> {
    let scope = select_scope(config, locale, version)?;
    let relative = crate::util::safe_join_relative(&scope.root, key)?;
    let local = crate::routing::file_path_to_route(key);
    let route = crate::scope::prefix_route(&scope.prefix, &local);
    Ok((relative, crate::util::join_base_path(&config.base, &route)))
}

#[cfg(feature = "engine")]
fn select_scope<'a>(
    config: &'a SiteConfig,
    locale: Option<&str>,
    version: Option<&str>,
) -> anyhow::Result<crate::scope::BuildScope<'a>> {
    let locale = locale.or_else(|| config.i18n.as_ref().map(|i| i.default_locale.as_str()));
    let version = version.or_else(|| {
        config.versions.as_ref().and_then(|v| {
            v.items
                .iter()
                .find(|item| crate::scope::is_current_version(v, &item.code))
                .map(|item| item.code.as_str())
        })
    });
    crate::scope::build_scopes(config)?
        .into_iter()
        .find(|scope| {
            scope.locale.map(|v| v.code.as_str()) == locale
                && scope.version.map(|v| v.code.as_str()) == version
        })
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Unknown documentation scope for locale {locale:?} and version {version:?}"
            )
        })
}

/// Resolve the configured output and reject any overlap with source or publication state.
pub fn output_dir(config: &SiteConfig, project_root: &Path) -> anyhow::Result<PathBuf> {
    let output = resolve_project_relative_path(project_root, &config.output_dir, "output_dir")?;
    let actual = resolved_location(&output)?;
    let root = resolved_location(project_root)?;
    anyhow::ensure!(
        actual != root && actual.starts_with(root),
        "output_dir must stay inside the project root: {}",
        output.display()
    );
    check_output_location(config, project_root, &output)?;
    Ok(output)
}

/// Validate an explicit library output path, which may be outside the project.
pub fn check_output_location(
    config: &SiteConfig,
    project_root: &Path,
    output: &Path,
) -> anyhow::Result<()> {
    let target = resolved_location(output)?;
    let transaction = resolved_location(&output_transaction_dir(&target)?)?;
    let mut inputs = vec![
        docs_root(config, project_root)?,
        project_root.join("templates"),
    ];
    if let Some(pack) = &config.theme.pack {
        inputs.push(project_root.join(pack).join("templates"));
    }
    if let Some(css) = &config.theme.custom_css {
        inputs.push(project_root.join(css));
    }
    for entry in &config.sass.entries {
        if let Some(input) = entry.first() {
            inputs.push(project_root.join(input));
        }
    }
    for input in inputs {
        let source = resolved_location(&input)?;
        for writable in [&target, &transaction] {
            anyhow::ensure!(
                !source.starts_with(writable) && !writable.starts_with(&source),
                "project input {} and output or transaction directory {} must not overlap",
                source.display(),
                writable.display()
            );
        }
    }
    Ok(())
}

/// Sibling directory used to stage and recover a generation on the same volume.
pub(crate) fn output_transaction_dir(output: &Path) -> anyhow::Result<PathBuf> {
    let name = output
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("output must have a directory name"))?;
    let mut state_name = std::ffi::OsString::from(".");
    state_name.push(name);
    state_name.push(".novel-publish");
    Ok(output.with_file_name(state_name))
}

// Resolve links in existing ancestors even on the first build, before the output exists.
pub(crate) fn resolved_location(path: &Path) -> anyhow::Result<PathBuf> {
    let absolute = std::path::absolute(if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    })?;
    let mut resolved = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::ParentDir => {
                resolved.pop();
            }
            Component::CurDir => {}
            component => resolved.push(component.as_os_str()),
        }
        if matches!(component, Component::Normal(_)) {
            match std::fs::canonicalize(&resolved) {
                Ok(actual) => resolved = actual,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    if std::fs::symlink_metadata(&resolved).is_ok_and(|entry| entry.is_symlink()) {
                        return Err(error.into());
                    }
                }
                Err(error) => return Err(error.into()),
            }
        }
    }
    Ok(resolved)
}

fn resolve_project_relative_path(
    project_root: &Path,
    configured: &str,
    field: &str,
) -> anyhow::Result<PathBuf> {
    if configured.trim().is_empty() {
        anyhow::bail!("{field} must be a non-empty project-relative path");
    }

    let relative = Path::new(configured);
    let mut out = project_root.to_path_buf();
    let mut saw_normal_component = false;

    for component in relative.components() {
        match component {
            Component::Normal(part) => {
                saw_normal_component = true;
                out.push(part);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                anyhow::bail!(
                    "{field} must be a project-relative path that stays inside the project root: {configured}"
                );
            }
        }
    }

    if !saw_normal_component {
        anyhow::bail!("{field} must not point at the project root");
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{SiteConfig, docs_root, output_dir};

    #[test]
    fn checked_project_paths_reject_escapes_and_project_root() {
        let config = SiteConfig {
            docs_dir: "../docs".to_string(),
            ..SiteConfig::default()
        };
        assert!(docs_root(&config, Path::new("project")).is_err());

        let config = SiteConfig {
            output_dir: ".".to_string(),
            ..SiteConfig::default()
        };
        assert!(output_dir(&config, Path::new("project")).is_err());
    }

    #[test]
    fn checked_project_paths_accept_plain_relative_paths() {
        let config = SiteConfig::default();
        assert_eq!(
            docs_root(&config, Path::new("project")).unwrap(),
            Path::new("project").join("docs")
        );
        assert_eq!(
            output_dir(&config, Path::new("project")).unwrap(),
            Path::new("project").join("dist")
        );
    }

    #[test]
    fn output_must_be_disjoint_from_content() {
        for (docs, output) in [
            ("content", "content"),
            ("docs", "docs/site"),
            ("src/docs", "src"),
            (".dist.novel-publish", "dist"),
            (".dist.novel-publish/stage/pages", "dist"),
        ] {
            let config = SiteConfig {
                docs_dir: docs.into(),
                output_dir: output.into(),
                ..SiteConfig::default()
            };
            assert!(output_dir(&config, Path::new("project")).is_err());
        }
    }
}
