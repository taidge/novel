use std::path::Path;

use crate::plugin::{BuiltSiteView, Plugin};
use crate::util::html_escape;

pub struct PwaPlugin;

impl Plugin for PwaPlugin {
    fn name(&self) -> &str {
        "pwa"
    }

    fn outputs(&self) -> &'static [crate::plugin::SiteOutput] {
        &[crate::plugin::SiteOutput::Manifest]
    }

    fn output(&self) -> Option<&dyn crate::plugin::OutputPlugin> {
        Some(self)
    }
}

impl crate::plugin::OutputPlugin for PwaPlugin {
    fn generate_files(
        &self,
        site: &BuiltSiteView<'_>,
    ) -> anyhow::Result<crate::plugin::OutputFiles> {
        if !site.config.pwa.enabled {
            return Ok(vec![]);
        }

        Ok(vec![
            (
                "manifest.webmanifest".to_string(),
                generate_manifest(site).into_bytes(),
            ),
            (
                "offline.html".to_string(),
                generate_offline_html(site).into_bytes(),
            ),
        ])
    }
}

fn generate_manifest(site: &BuiltSiteView) -> String {
    let name = site
        .config
        .pwa
        .name
        .as_deref()
        .unwrap_or(&site.config.title);
    let short_name = site.config.pwa.short_name.as_deref().unwrap_or(name);
    let manifest = serde_json::json!({
        "name": name,
        "short_name": short_name,
        "description": site.config.description,
        "start_url": with_base(site, "/"),
        "scope": with_base(site, "/"),
        "display": site.config.pwa.display,
        "theme_color": site.config.pwa.theme_color,
        "background_color": site.config.pwa.background_color,
    });
    serde_json::to_string_pretty(&manifest).unwrap_or_else(|_| "{}".to_string())
}

/// Build the worker after templates, plugins and static assets have emitted
/// their files. Hash final bytes in stable path order, excluding the worker.
pub(crate) fn generate_service_worker(
    site: &BuiltSiteView,
    output: &Path,
) -> anyhow::Result<String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::io::Read;
    let mut revision = DefaultHasher::new();
    let mut urls = vec![with_base(site, "offline.html")];
    if output.join("index.html").is_file() {
        urls.push(with_base(site, "/"));
    }
    let mut buffer = [0u8; 16 * 1024];
    for entry in walkdir::WalkDir::new(output).sort_by_file_name() {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry
            .path()
            .strip_prefix(output)?
            .to_string_lossy()
            .replace('\\', "/");
        path.hash(&mut revision);
        let mut file = std::fs::File::open(entry.path())?;
        file.metadata()?.len().hash(&mut revision);
        loop {
            let n = file.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            revision.write(&buffer[..n]);
        }
        if (path.starts_with("assets/") && (path.ends_with(".css") || path.ends_with(".js")))
            || (path == "assets/search-index.json" && site.config.pwa.cache_search_index)
        {
            const ESCAPE: &percent_encoding::AsciiSet = &percent_encoding::CONTROLS
                .add(b' ')
                .add(b'#')
                .add(b'?')
                .add(b'%')
                .add(b'"')
                .add(b'<')
                .add(b'>');
            let encoded = percent_encoding::utf8_percent_encode(&path, ESCAPE).to_string();
            urls.push(with_base(site, &encoded));
        }
    }
    for page in site.content_pages() {
        if page.frontmatter.noindex || page.frontmatter.layout.as_deref() == Some("404") {
            continue;
        }
        let route = &page.route.route_path;
        if crate::builder::route_to_file_path(output, route)?.is_file() {
            urls.push(with_base(site, route));
        }
    }
    urls.sort();
    urls.dedup();
    let urls_json = serde_json::to_string(&urls).unwrap_or_else(|_| "[]".to_string());
    urls.hash(&mut revision);
    let offline_url_json = serde_json::to_string(&with_base(site, "offline.html"))
        .unwrap_or_else(|_| "\"/offline.html\"".to_string());

    Ok(format!(
        r#"const CACHE_PREFIX = 'novel:pwa:' + encodeURIComponent(self.registration.scope) + ':';
const CACHE_NAME = CACHE_PREFIX + '{revision:016x}';
const PRECACHE_URLS = {urls_json};

self.addEventListener('install', event => {{
  const requests = PRECACHE_URLS.map(url => new Request(url, {{cache: 'reload'}}));
  event.waitUntil(caches.open(CACHE_NAME).then(cache => cache.addAll(requests)).then(() => self.skipWaiting()));
}});

self.addEventListener('activate', event => {{
  event.waitUntil(caches.keys().then(keys => Promise.all(
    keys.filter(key => key.startsWith(CACHE_PREFIX) && key !== CACHE_NAME).map(key => caches.delete(key))
  )).then(() => self.clients.claim()));
}});

self.addEventListener('fetch', event => {{
  const request = event.request;
  if (request.method !== 'GET' || !request.url.startsWith(self.registration.scope)) return;
  event.respondWith((async () => {{
    const cache = await caches.open(CACHE_NAME);
    if (request.mode !== 'navigate') {{
      const cached = await cache.match(request);
      if (cached) return cached;
    }}
    let response;
    try {{
      response = await fetch(request);
    }} catch (error) {{
      if (request.mode === 'navigate') {{
        const fallback = await cache.match(request) || await cache.match({offline_url_json});
        if (fallback) return fallback;
      }}
      throw error;
    }}
    if (response.ok) {{
      try {{ await cache.put(request, response.clone()); }} catch (_) {{ /* The online response remains usable when storage is full. */ }}
    }}
    return response;
  }})());
}});
"#,
        revision = revision.finish(),
        urls_json = urls_json,
        offline_url_json = offline_url_json
    ))
}

fn generate_offline_html(site: &BuiltSiteView) -> String {
    format!(
        r#"<!DOCTYPE html>
<html lang="{lang}">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>Offline | {title}</title>
<style>body{{font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif;margin:0;min-height:100vh;display:grid;place-items:center;background:#fff;color:#1a1a2e}}main{{max-width:36rem;padding:2rem}}h1{{font-size:1.5rem}}</style>
</head>
<body><main><h1>Offline</h1><p>This page is not available offline yet.</p></main></body>
</html>
"#,
        lang = html_escape(&site.config.lang),
        title = html_escape(&site.config.title)
    )
}

fn with_base(site: &BuiltSiteView, path: &str) -> String {
    crate::util::join_base_path(&site.config.base, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SiteConfig;
    use crate::plugin::BuiltSiteView;

    #[test]
    fn disabled_pwa_generates_no_files() {
        let config = SiteConfig::default();
        let nav = Vec::new();
        let sidebar = std::collections::HashMap::new();
        let site = BuiltSiteView {
            has_redirects: false,
            config: &config,
            pages: &[],
            nav: &nav,
            sidebar: &sidebar,
            project_root: None,
        };

        assert!(
            crate::plugin::output_files(&PwaPlugin, &site)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn worker_uses_the_actual_staged_files() {
        let config = SiteConfig::default();
        let sidebar = std::collections::HashMap::new();
        let site = BuiltSiteView {
            has_redirects: false,
            config: &config,
            pages: &[],
            nav: &[],
            sidebar: &sidebar,
            project_root: None,
        };
        let root = tempfile::tempdir().unwrap();
        let worker = || generate_service_worker(&site, root.path()).unwrap();
        let initial = worker();
        assert!(!initial.contains("search-index.json"));
        assert!(!initial.contains(r#""/""#));
        std::fs::write(root.path().join("index.html"), "old footer").unwrap();
        let old = worker();
        assert_eq!(old, worker());
        assert_ne!(old, initial);
        std::fs::write(root.path().join("index.html"), "new footer").unwrap();
        assert_ne!(worker(), old);
        assert!(old.contains("encodeURIComponent(self.registration.scope)"));
        assert!(old.contains("key.startsWith(CACHE_PREFIX)"));
    }

    #[test]
    fn enabled_pwa_emits_manifest_and_offline_page_before_finalization() {
        let mut config = SiteConfig::default();
        config.pwa.enabled = true;
        let nav = Vec::new();
        let sidebar = std::collections::HashMap::new();
        let site = BuiltSiteView {
            has_redirects: false,
            config: &config,
            pages: &[],
            nav: &nav,
            sidebar: &sidebar,
            project_root: None,
        };

        let outputs = crate::plugin::output_files(&PwaPlugin, &site).unwrap();
        let names: Vec<&str> = outputs.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, vec!["manifest.webmanifest", "offline.html"]);
    }
}
