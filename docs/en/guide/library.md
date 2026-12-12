---
title: Library API
description: Embed Novel in Rust applications and build sites through the library API.
---

# Library API

Novel can run standalone as a CLI, or be embedded as a library in your own Rust application — a web server, a build tool, or anything else.

## Add the dependency

```toml title="Cargo.toml"
[dependencies]
novel-core = "0.8"
```

## Upgrading from 0.7

The `novel` CLI keeps its install command. Rust applications and plugins now use one library, `novel-core`. Upgrade plugins together with their host so both use the same trait and model types.

| 0.7 import | 0.8 import or operation |
| --- | --- |
| `novel_shared::config::SiteConfig` | `novel_core::config::SiteConfig` |
| `novel_shared::types::{FrontMatter, Hero}` | `novel_core::model::content::{FrontMatter, Hero}` |
| `novel_shared::types::{PageData, RouteMeta, TocItem}` | `novel_core::model::page::{PageData, RouteMeta, TocItem}` |
| `novel_shared::types::{NavItem, SidebarItem}` | `novel_core::model::navigation::{NavItem, SidebarItem}` |
| `novel_shared::types::SearchIndexEntry` | `novel_core::model::search::SearchIndexEntry` |
| Checked source/output paths on `SiteConfig` | `novel_core::project::{docs_root, output_dir, check_output_location}` |

Editors and index readers can use these modules with `novel-core = { version = "0.8", default-features = false }`. Applications that built sites with defaults disabled in 0.7 need to enable `engine` or use the defaults in 0.8. `RouteMeta::relative_path` is the source key within the content scope. `absolute_path` is an `Option<PathBuf>` containing a disk path for filesystem sources. Embedded and virtual pages have no disk path.

The lightweight model includes `model::content::CollectionConfig` for `_collection.toml`, `model::navigation::MetaEntry` for `_meta.json`, and `model::content::FrontMatter` for author metadata.

### Plugin and renderer changes

- `Plugin::on_site` initializes one instance per build. Read its settings from `config.plugins`. To process source content, implement `ContentPlugin` and return `Some(self)` from `Plugin::content`.
- `on_scope` runs once per version and locale pair. The Markdown hook receives a full input key, including any scope prefix. `transform_html` receives a parsed page and scope. Return `Ok(Some(html))` to replace the body or `Ok(None)` to keep it.
- `generate_pages` receives visible source pages and `input.scope`. Use `input.scope.source_key(&page.route.relative_path)` to resolve a source key. Return scope-local virtual pages such as `VirtualPage::new("/reference", "Reference", html)`. Virtual pages have no source key.
- `Plugin::observer` selects a `PageObserver` for validated pages. This callback does not confirm publication. `Plugin::output` selects an `OutputPlugin`. Its `generate_files` returns `Ok(vec![])` when there are no extra files. To stop the build or write, return an error.
- Hooks return `novel_core::plugin::PluginResult<T>`. Downcast a build or write error to `novel_core::error::NovelError` and match `NovelError::Plugin` to inspect the plugin, stage, optional version, locale and source key, and original cause.
- Call `.with_standard_plugins()` to use the CLI's output plugins in an embedded build. On the development branch, individual plugins take a factory such as `.plugin(MyPlugin::default)` or `.plugin(|| MyPlugin::new())`. Each build creates fresh instances and keeps them for subsequent writes. Only share external state across builds intentionally, for example for metrics. The 0.8 release takes a plugin instance directly.
- Pass a `novel_core::template::TemplateRenderer` to `.with_renderer(renderer)` on either builder to select your own backend. Implementations receive `RenderContext<'_>` for regular pages, generated lists and error pages. `template::Paginator` and `template::PageRef` name the pagination types. `template::MiniJinjaHook::register` extends the built-in MiniJinja backend.

## Quick Start

Build a docs site and write it to disk in three lines:

```rust
use novel_core::{DirNovel, Novel};

let site = DirNovel::new("docs").build()?;
site.write_to("dist")?;
```

## Loading from `novel.toml`

If you have a project with a `novel.toml` config file:

```rust
use novel_core::{DirNovel, Novel};

let site = DirNovel::load(".")?.build()?;
site.write_to_default_output()?;
```

## Builder API

Customise the site programmatically with the builder pattern:

```rust
use novel_core::{DirNovel, Novel};

let site = DirNovel::new("docs")
    .title("My API Reference")
    .description("Generated docs for my-crate")
    .base("/docs/")
    .site_url("https://example.com")
    .with_theme(|t| {
        t.dark_mode = true;
        t.footer = Some("Built with Novel".into());
        t.show_git_updated_at = true;
    })
    .build()?;

site.write_to("./output")?;
```

Available builder methods:

| Method | Description |
|--------|-------------|
| `title()` | Site title |
| `description()` | Site description |
| `base()` | Base URL path (e.g. `"/docs/"`) |
| `lang()` | Language code (default `"en"`) |
| `output_dir()` | Output directory name |
| `site_url()` | Full URL for sitemap/RSS |
| `theme()` | Replace the theme config |
| `with_theme()` | Mutate theme config via closure |
| `config()` | Replace settings while keeping the selected input root |

### Content roots and scopes

Choose the input when constructing the builder. `DirNovel::new("book/content")` keeps reading from that directory even after `.config(...)` or `.config_mut()`. `DirNovel::load(root)` resolves `docs_dir` from the project configuration once. Create another builder to switch inputs. The former `.project_root(...)` setter has been removed. Put the desired relative `docs_dir` in the project's `novel.toml` when file embeds need a different project root.

`EmbedNovel::<Docs>::new().config(config)` treats the embedded files as the contents of the documentation root. It uses the same version and language directories, collection markers, navigation, public asset paths and `data/` files as a directory build. Only physical files have absolute paths and Git timestamps.

Every configured language and version directory must contain files. The configured current version and default language must exist. Each language of the current version needs a published home page for the root redirect. Missing scopes and conflicting route prefixes stop the build before publication. Data paths with the same key (such as `data/team.toml` and `data/team.json`) or overlapping keys (such as `data/team.json` and `data/team/member.json`) are rejected.

## The `BuiltSite`

Calling `.build()` returns a `BuiltSite` which holds all processed pages and can render HTML on demand.

### Access pages

```rust
let site = DirNovel::new("docs").build()?;

for page in site.routes() {
    println!("{}: {}", page.route_path(), page.title());
}

// content lookup
if let Some(page) = site.page("/guide/intro") {
    println!("Found: {}", page.title);
}
```

Use `routes()` and `route(path)` for content pages, paginated lists and taxonomy overviews. Pass the site-relative path, including the locale and version when present, without the deployment base. `pages()` and `page(path)` expose content documents only. Page lookup precedes publication overrides such as redirects.

### Render individual pages

```rust
let site = DirNovel::new("docs").build()?;

// render one page to a full HTML string
if let Some(page) = site.route("/posts/") {
    let html = site.render_page(page)?;
    println!("{}", html);
}

// render the 404 page
let not_found_html = site.render_404()?;
```

### Static assets

```rust
let css: &str = site.css();   // the stylesheet
let js: &str  = site.js();    // the client-side script
```

### Generated data

```rust
// search index as JSON
let json: String = site.search_index_json()?;

// sitemap XML (None if site_url is not set)
if let Some(xml) = site.sitemap_xml() {
    std::fs::write("sitemap.xml", xml)?;
}

// Atom/RSS feed (None if site_url is not set)
if let Some(xml) = site.feed_xml() {
    std::fs::write("feed.xml", xml)?;
}
```

### Inspecting a publication

`site.publication_plan().files()` iterates over relative destinations and their owners, including reserved metadata. Use `owner("guide/index.html")` to inspect a file or `contains_url_path("/guide/")` to check a site-relative path. Only an explicit redirect can replace a page. Duplicate files and file/directory conflicts fail the build.

`OutputPlugin::generate_files` runs once during the build, before page observers. Use the supplied site view to produce bytes. They stay in memory for repeated checks and writes. `validate_manifest` can reject the complete plan before rendering. `on_published` runs only after a successful installation, never during `check_output`.

## Embedding in a Web Server

Here is a minimal example using Axum:

```rust title="server.rs"
use std::sync::Arc;

use axum::{Router, routing::get, extract::Path, response::Html};
use novel_core::{DirNovel, Novel};

#[tokio::main]
async fn main() {
    // build once at startup
    let site = Arc::new(DirNovel::new("docs")
        .title("My App Docs")
        .build()
        .expect("failed to build docs"));

    // serve pages
    let app = Router::new()
        .route("/docs/{*path}", get(move |Path(path): Path<String>| {
            let route = format!("/{}", path);
            let html = site.route(&route)
                .and_then(|p| site.render_page(p).ok())
                .unwrap_or_else(|| site.render_404().unwrap());
            async move { Html(html) }
        }));

    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000")
        .await.unwrap();
    axum::serve(listener, app).await.unwrap();
}
```


### Direct Salvo integration

Enable the optional integration when Novel is hosted inside a Salvo
application:

```toml title="Cargo.toml"
[dependencies]
novel-core = { version = "0.8", features = ["salvo"] }
```

```rust
use novel_core::{DirNovel, Novel};
use salvo::prelude::*;

let docs = DirNovel::new("docs").build()?;
let router = Router::new().push(
    Router::with_path("docs").push(docs.into_salvo_router()?)
);
```

`into_salvo_router` is fallible: errors while preparing the generated files
are returned instead of creating a router that silently serves incomplete
output.

## Workflow Comparison

::: tabs
== CLI (standalone)

```bash
novel build
novel dev
novel preview
```

== Library (embedded)

```rust
let site = DirNovel::new("docs").build()?;
site.write_to("dist")?;

// or serve directly from memory
let html = site.render_page(page)?;
```
:::

## Editing navigation in place

On the development branch, implement `NavigationHook` and return `Some(self)` from `Plugin::navigation`. Novel passes both mutable trees to each registered hook in order, once per scope, before adding URL prefixes. `NavigationInputs` provides read-only access to the pages, configuration and project root. Register this example with `.plugin(|| Alphabetical)`.

```rust
use std::collections::HashMap;
use novel_core::model::navigation::{NavItem, SidebarItem};
use novel_core::plugin::{NavigationHook, NavigationInputs, Plugin};

struct Alphabetical;

impl Plugin for Alphabetical {
    fn name(&self) -> &str { "alphabetical" }
    fn navigation(&self) -> Option<&dyn NavigationHook> { Some(self) }
}

impl NavigationHook for Alphabetical {
    fn transform(
        &self,
        _input: &NavigationInputs<'_>,
        nav: &mut Vec<NavItem>,
        _sidebar: &mut HashMap<String, Vec<SidebarItem>>,
    ) -> anyhow::Result<()> {
        nav.sort_by(|a, b| a.text.cmp(&b.text));
        Ok(())
    }
}
```
