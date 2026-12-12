use std::path::{Component, Path};

use crate::plugin::{BuiltSiteView, Plugin};
use crate::util::html_escape;

pub struct RedirectsPlugin;

impl Plugin for RedirectsPlugin {
    fn name(&self) -> &str {
        "redirects"
    }

    fn outputs(&self) -> &'static [crate::plugin::SiteOutput] {
        &[crate::plugin::SiteOutput::Redirects]
    }

    fn output(&self) -> Option<&dyn crate::plugin::OutputPlugin> {
        Some(self)
    }
}

impl crate::plugin::OutputPlugin for RedirectsPlugin {
    fn generate_files(
        &self,
        site: &BuiltSiteView<'_>,
    ) -> anyhow::Result<crate::plugin::OutputFiles> {
        let mut files = Vec::new();
        let render = |from: &str, to: &str| {
            let target = if to.starts_with('/') {
                crate::util::join_base_path(&site.config.base, to)
            } else {
                to.to_owned()
            };
            redirect_html(
                from,
                to,
                site.config.site_url.as_deref(),
                &site.config.base,
                &target,
            )
        };

        // Collect redirects from frontmatter aliases
        for page in site.pages {
            for alias in &page.frontmatter.aliases {
                let target = &page.route.route_path;
                let html = render(alias, target);
                if let Some(path) = alias_to_file_path(alias) {
                    files.push((path, html.into_bytes()));
                } else {
                    tracing::warn!("Skipping invalid redirect alias path: {alias}");
                }
            }

            // Handle redirect frontmatter (page itself redirects elsewhere)
            if let Some(ref redirect_to) = page.frontmatter.redirect {
                let from = &page.route.route_path;
                let html = render(from, redirect_to);
                // This overwrites the page's own output — the redirect takes priority
                if let Some(path) = alias_to_file_path(from) {
                    files.push((path, html.into_bytes()));
                } else {
                    tracing::warn!("Skipping invalid redirect source path: {from}");
                }
            }
        }

        // Global redirects from config
        for (from, to) in &site.config.redirects {
            let html = render(from, to);
            if let Some(path) = alias_to_file_path(from) {
                files.push((path, html.into_bytes()));
            } else {
                tracing::warn!("Skipping invalid redirect source path: {from}");
            }
        }

        Ok(files)
    }
}

fn alias_to_file_path(alias: &str) -> Option<String> {
    let trimmed = alias.trim_matches('/');
    if trimmed.is_empty() {
        return Some("index.html".to_string());
    }

    let mut parts = Vec::new();
    for component in Path::new(trimmed).components() {
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy().to_string()),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(format!("{}/index.html", parts.join("/")))
    }
}

fn redirect_html(
    _from: &str,
    to: &str,
    site_url: Option<&str>,
    base_path: &str,
    target: &str,
) -> String {
    let canonical = match site_url {
        Some(base) if to.starts_with('/') && !to.starts_with("//") => {
            crate::util::join_site_url(base, base_path, to)
        }
        None => target.to_string(),
        Some(_) => to.to_string(),
    };
    let to = target;
    let to_html = html_escape(to);
    let canonical_html = html_escape(&canonical);
    let to_js = js_string_literal(to);

    format!(
        r#"<!DOCTYPE html>
<html>
<head>
    <meta charset="UTF-8">
    <meta http-equiv="refresh" content="0; url={to_html}">
    <link rel="canonical" href="{canonical_html}">
    <title>Redirecting...</title>
</head>
<body>
    <p>Redirecting to <a href="{to_html}">{to_html}</a>...</p>
    <script>window.location.replace({to_js});</script>
</body>
</html>"#,
        to_html = to_html,
        canonical_html = canonical_html,
        to_js = to_js,
    )
}

fn js_string_literal(s: &str) -> String {
    serde_json::to_string(s)
        .unwrap_or_else(|_| "\"/\"".to_string())
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

#[cfg(test)]
mod tests {
    use super::{alias_to_file_path, redirect_html};

    #[test]
    fn redirect_escapes_html_and_js_contexts() {
        let html = redirect_html(
            "/old",
            r#"/x" autofocus onfocus="alert(1)</script><script>alert(2)</script>"#,
            None,
            "/",
            r#"/x" autofocus onfocus="alert(1)</script><script>alert(2)</script>"#,
        );

        assert!(html.contains("&quot; autofocus onfocus=&quot;alert(1)&lt;/script&gt;"));
        assert!(html.contains(r#"window.location.replace("/x\" autofocus"#));
        assert!(html.contains(r#"\u003c/script\u003e"#));
        assert!(!html.contains(r#"<script>alert(2)</script>"#));
    }

    #[test]
    fn redirect_alias_paths_cannot_escape_output_dir() {
        assert_eq!(
            alias_to_file_path("/old/path"),
            Some("old/path/index.html".to_string())
        );
        assert_eq!(alias_to_file_path("/../secret"), None);
        assert_eq!(alias_to_file_path("/guide/../../secret"), None);
    }
}
