use crate::plugin::{BuiltSiteView, Plugin};
use crate::util::html_escape;
use crate::{CSS_CONTENT, JS_CONTENT};

pub struct PwaPlugin;

impl Plugin for PwaPlugin {
    fn name(&self) -> &str {
        "pwa"
    }

    fn outputs(&self) -> &'static [crate::plugin::SiteOutput] {
        &[crate::plugin::SiteOutput::Manifest]
    }

    fn on_build_complete(&self, site: &BuiltSiteView) -> Vec<(String, Vec<u8>)> {
        if !site.config.pwa.enabled {
            return vec![];
        }

        vec![
            (
                "manifest.webmanifest".to_string(),
                generate_manifest(site).into_bytes(),
            ),
            (
                "service-worker.js".to_string(),
                generate_service_worker(site).into_bytes(),
            ),
            (
                "offline.html".to_string(),
                generate_offline_html(site).into_bytes(),
            ),
        ]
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

fn generate_service_worker(site: &BuiltSiteView) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut revision = DefaultHasher::new();
    site.config.title.hash(&mut revision);
    site.config.description.hash(&mut revision);
    CSS_CONTENT.hash(&mut revision);
    JS_CONTENT.hash(&mut revision);
    for page in site.content_pages() {
        page.route.route_path.hash(&mut revision);
        page.title.hash(&mut revision);
        page.description.hash(&mut revision);
        page.content_html.hash(&mut revision);
    }
    let mut urls = vec![
        with_base(site, "/"),
        with_base(site, "offline.html"),
        with_base(site, &format!("assets/{}", css_filename(site))),
        with_base(site, &format!("assets/{}", js_filename(site))),
    ];
    if site.config.pwa.cache_search_index {
        urls.push(with_base(site, "assets/search-index.json"));
    }
    for page in site.content_pages() {
        if page.frontmatter.noindex
            || page.frontmatter.redirect.is_some()
            || page.frontmatter.layout.as_deref() == Some("404")
        {
            continue;
        }
        urls.push(with_base(site, &page.route.route_path));
    }
    urls.sort();
    urls.dedup();
    let urls_json = serde_json::to_string(&urls).unwrap_or_else(|_| "[]".to_string());
    urls.hash(&mut revision);
    let offline_url_json = serde_json::to_string(&with_base(site, "offline.html"))
        .unwrap_or_else(|_| "\"/offline.html\"".to_string());

    format!(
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
    )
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

fn css_filename(site: &BuiltSiteView) -> String {
    if site.config.asset_fingerprint {
        format!(
            "style.{:08x}.css",
            crate::util::fnv1a(CSS_CONTENT.as_bytes())
        )
    } else {
        "style.css".to_string()
    }
}

fn js_filename(site: &BuiltSiteView) -> String {
    if site.config.asset_fingerprint {
        format!("main.{:08x}.js", crate::util::fnv1a(JS_CONTENT.as_bytes()))
    } else {
        "main.js".to_string()
    }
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
            config: &config,
            pages: &[],
            nav: &nav,
            sidebar: &sidebar,
            project_root: None,
        };

        assert!(PwaPlugin.on_build_complete(&site).is_empty());
    }

    #[test]
    fn revises_the_scoped_cache_when_page_text_changes_at_the_same_url() {
        let config = SiteConfig::default();
        let mut page: crate::model::page::PageData = serde_json::from_value(serde_json::json!({
            "route": { "route_path": "/guide", "absolute_path": null, "relative_path": "guide.md", "page_name": "guide" },
            "title": "Guide", "description": "", "content_html": "<p>old</p>", "toc": [], "frontmatter": {}
        })).unwrap();
        let sidebar = std::collections::HashMap::new();
        let render = |page: &crate::model::page::PageData| {
            generate_service_worker(&BuiltSiteView {
                config: &config,
                pages: std::slice::from_ref(page),
                nav: &[],
                sidebar: &sidebar,
                project_root: None,
            })
        };
        let first = render(&page);
        assert_eq!(first, render(&page));
        page.content_html = "<p>updated</p>".into();
        assert_ne!(first, render(&page));
        assert!(first.contains("encodeURIComponent(self.registration.scope)"));
        assert!(first.contains("key.startsWith(CACHE_PREFIX)"));
    }

    #[test]
    fn enabled_pwa_generates_manifest_and_service_worker() {
        let mut config = SiteConfig::default();
        config.pwa.enabled = true;
        let nav = Vec::new();
        let sidebar = std::collections::HashMap::new();
        let site = BuiltSiteView {
            config: &config,
            pages: &[],
            nav: &nav,
            sidebar: &sidebar,
            project_root: None,
        };

        let outputs = PwaPlugin.on_build_complete(&site);
        let names: Vec<&str> = outputs.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            vec!["manifest.webmanifest", "service-worker.js", "offline.html"]
        );
    }
}
