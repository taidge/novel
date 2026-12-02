use std::path::{Path, PathBuf};

use novel_shared::NavItem;
use novel_shared::config::{LocaleConfig, SiteConfig, VersionConfig};

use crate::{
    combine_route_prefixes, config_for_locale, is_current_version, normalize_route_prefix,
    version_dir, version_route_prefix,
};

pub(crate) struct BuildScope<'a> {
    pub root: PathBuf,
    pub prefix: String,
    pub version: Option<&'a VersionConfig>,
    pub locale: Option<&'a LocaleConfig>,
    pub config: SiteConfig,
    pub default: bool,
}

pub(crate) struct RenderScope {
    pub prefix: String,
    pub source_dir: PathBuf,
    pub config: SiteConfig,
    pub nav: Vec<NavItem>,
}

pub(crate) fn build_scopes<'a>(
    site: &'a SiteConfig,
    root: &Path,
) -> anyhow::Result<Vec<BuildScope<'a>>> {
    let mut versions = vec![(None, root.to_path_buf(), String::new(), true)];
    if let Some(settings) = site.versions.as_ref().filter(|v| !v.items.is_empty()) {
        versions.clear();
        for version in &settings.items {
            if version.code.trim().is_empty() {
                anyhow::bail!("Documentation version code is empty");
            }
            versions.push((
                Some(version),
                crate::util::safe_join_relative(root, version_dir(version))?,
                version_route_prefix(settings, version),
                is_current_version(settings, &version.code),
            ));
        }
    }
    let mut scopes = Vec::new();
    for (version, root, prefix, current) in versions {
        if let Some(i18n) = &site.i18n {
            for locale in &i18n.locales {
                scopes.push(BuildScope {
                    root: crate::util::safe_join_relative(&root, &locale.dir)?,
                    prefix: combine_route_prefixes(&prefix, &normalize_route_prefix(&locale.code)),
                    config: config_for_locale(site, locale),
                    version,
                    locale: Some(locale),
                    default: current && locale.code == i18n.default_locale,
                });
            }
        } else {
            scopes.push(BuildScope {
                root,
                prefix,
                config: site.clone(),
                version,
                locale: None,
                default: current,
            });
        }
    }
    Ok(scopes)
}
