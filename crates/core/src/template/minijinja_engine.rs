use std::path::{Component, Path, PathBuf};

use minijinja::{Environment, Error as MiniJinjaError, ErrorKind, Value};
use rust_embed::Embed;

use super::{RenderContext, TemplateRenderer};
use crate::config::SiteConfig;
use crate::error::{NovelError, NovelResult};
use crate::plugin::Plugin;

const REQUIRED_TEMPLATES: [&str; 8] = [
    "base.html",
    "doc.html",
    "home.html",
    "page.html",
    "blog.html",
    "404.html",
    "list.html",
    "terms.html",
];

#[derive(Embed)]
#[folder = "templates/"]
struct Templates;

fn template_path(template_dir: &Path, name: &str) -> Option<PathBuf> {
    let relative = Path::new(name);
    if relative.is_absolute() {
        return None;
    }
    if relative.components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return None;
    }
    Some(template_dir.join(relative))
}

fn load_template_from_dir(
    template_dir: &Path,
    name: &str,
) -> Result<Option<String>, MiniJinjaError> {
    let Some(path) = template_path(template_dir, name) else {
        return Ok(None);
    };
    if !path.is_file() {
        return Ok(None);
    }
    std::fs::read_to_string(&path).map(Some).map_err(|err| {
        MiniJinjaError::new(
            ErrorKind::InvalidOperation,
            format!("failed to read template {}", path.display()),
        )
        .with_source(err)
    })
}

fn load_embedded_template(name: &str) -> Result<Option<String>, MiniJinjaError> {
    let Some(file) = Templates::get(name) else {
        return Ok(None);
    };
    std::str::from_utf8(file.data.as_ref())
        .map(|template| Some(template.to_owned()))
        .map_err(|err| {
            MiniJinjaError::new(
                ErrorKind::InvalidOperation,
                format!("embedded template {name} is not valid UTF-8"),
            )
            .with_source(err)
        })
}

/// MiniJinja (Jinja2-compatible) template renderer — the default engine.
pub struct MiniJinjaRenderer {
    env: Environment<'static>,
}

impl MiniJinjaRenderer {
    pub fn new(
        project_root: Option<&Path>,
        plugins: &[Box<dyn Plugin>],
        config: &SiteConfig,
    ) -> NovelResult<Self> {
        let mut env = Environment::new();
        let template_dir = project_root.map(|p| p.join("templates"));
        let theme_pack_dir: Option<PathBuf> = match config.theme.pack.as_ref() {
            Some(p) => {
                let pack_dir = match project_root {
                    Some(root) => crate::util::safe_join_relative(root, Path::new(p))?,
                    None => crate::util::safe_join_relative(Path::new("."), Path::new(p))?,
                };
                Some(pack_dir.join("templates"))
            }
            None => None,
        };

        env.set_loader(move |name| {
            if let Some(ref dir) = template_dir
                && let Some(template) = load_template_from_dir(dir, name)?
            {
                return Ok(Some(template));
            }
            if let Some(ref dir) = theme_pack_dir
                && let Some(template) = load_template_from_dir(dir, name)?
            {
                return Ok(Some(template));
            }
            load_embedded_template(name)
        });

        for name in REQUIRED_TEMPLATES {
            env.get_template(name)
                .map_err(|e| NovelError::Template(e.to_string()))?;
        }

        // Register built-in template shortcodes (asset_url, image_set).
        let base = config.base.clone();
        let base_for_asset = base.clone();
        env.add_function("asset_url", move |path: String| -> Value {
            let trimmed_base = base_for_asset.trim_end_matches('/');
            let trimmed_path = path.trim_start_matches('/');
            Value::from(format!("{}/{}", trimmed_base, trimmed_path))
        });

        let base_for_route = base.clone();
        env.add_function("route_url", move |path: String| -> Value {
            Value::from(crate::util::join_base_path(&base_for_route, &path))
        });

        let base_for_absolute = base.clone();
        let site_url_for_absolute = config.site_url.clone();
        env.add_function("absolute_url", move |path: String| -> Value {
            let url = match site_url_for_absolute.as_deref() {
                Some(site_url) => crate::util::join_site_url(site_url, &base_for_absolute, &path),
                None => crate::util::join_base_path(&base_for_absolute, &path),
            };
            Value::from(url)
        });

        let variants = if let Some(root) = project_root.filter(|_| !config.images.sizes.is_empty())
        {
            let docs = crate::project::docs_root(config, root)
                .map_err(|error| NovelError::Config(error.to_string()))?;
            crate::assets::images::variants(&config.images, &docs)
                .map_err(|error| NovelError::Config(format!("images: {error:#}")))?
        } else {
            Default::default()
        };
        env.add_function("image_set", move |path: String, sizes: Vec<u32>| -> Value {
            let parts: Vec<_> = variants
                .get(path.trim_start_matches('/'))
                .into_iter()
                .flatten()
                .filter(|(width, _)| sizes.contains(width))
                .map(|(width, file)| {
                    format!("{} {width}w", crate::util::join_base_path(&base, file))
                })
                .collect();
            Value::from(parts.join(", "))
        });

        for plugin in plugins {
            if let Some(hook) = plugin.template() {
                crate::plugin::invoke(
                    plugin.as_ref(),
                    crate::plugin::PluginStage::Template,
                    None,
                    None,
                    hook.register(&mut env),
                )?;
            }
        }

        Ok(Self { env })
    }
}

impl TemplateRenderer for MiniJinjaRenderer {
    fn render(&self, template_name: &str, ctx: &RenderContext) -> NovelResult<String> {
        let tmpl = self
            .env
            .get_template(template_name)
            .map_err(|e| NovelError::Template(e.to_string()))?;
        tmpl.render(minijinja::value::Serde(ctx))
            .map_err(|e| NovelError::Template(e.to_string()))
    }
}
