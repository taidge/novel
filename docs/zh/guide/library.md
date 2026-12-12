---
title: 库 API
description: 在 Rust 应用中嵌入 Novel,并通过库 API 构建站点。
---

# 库 API

Novel 可以作为 CLI 独立运行,也可以作为库嵌入到你自己的 Rust 应用中 —— 无论是 Web 服务器、构建工具还是其他任何地方。

## 添加依赖

```toml title="Cargo.toml"
[dependencies]
novel-core = "0.8"
```

## 从 0.7 升级

`novel` CLI 的安装命令保持一致。Rust 宿主和插件统一依赖 `novel-core`，两者需一起升级，以便使用同一版本的 trait 和数据类型。

| 0.7 的导入或操作 | 0.8 的导入或操作 |
| --- | --- |
| `novel_shared::config::SiteConfig` | `novel_core::config::SiteConfig` |
| `novel_shared::types::{FrontMatter, Hero}` | `novel_core::model::content::{FrontMatter, Hero}` |
| `novel_shared::types::{PageData, RouteMeta, TocItem}` | `novel_core::model::page::{PageData, RouteMeta, TocItem}` |
| `novel_shared::types::{NavItem, SidebarItem}` | `novel_core::model::navigation::{NavItem, SidebarItem}` |
| `novel_shared::types::SearchIndexEntry` | `novel_core::model::search::SearchIndexEntry` |
| `SiteConfig` 上检查源目录、输出目录的方法 | `novel_core::project::{docs_root, output_dir, check_output_location}` |

配置编辑器和索引读取器可声明 `novel-core = { version = "0.8", default-features = false }`。如果宿主以前在 0.7 关闭默认特性后仍用库建站，升级时需要开启 `engine` 或恢复默认特性。`RouteMeta::relative_path` 是内容在当前语言和版本目录下的源文件标识。`absolute_path` 现在是 `Option<PathBuf>`，磁盘源包含绝对路径，嵌入页和虚拟页取 `None`。

轻量模型还提供 `model::content::CollectionConfig`（`_collection.toml`）、`model::navigation::MetaEntry`（`_meta.json`）和 `model::content::FrontMatter`（作者填写的页头元数据）。

### 插件和渲染器迁移

- 每次构建只调用一次 `Plugin::on_site`，从 `config.plugins` 读取配置。处理源内容时实现 `ContentPlugin`，并在 `Plugin::content` 中返回 `Some(self)`。
- 每个版本与语言组合会调用一次 `on_scope`。Markdown 钩子接收包含作用域前缀的完整源键。`transform_html` 接收解析后的页面与作用域。返回 `Ok(Some(html))` 替换正文，返回 `Ok(None)` 保留正文。
- `generate_pages` 接收可见的源页面与 `input.scope`。使用 `input.scope.source_key(&page.route.relative_path)` 取得源键。虚拟页使用作用域内路由，例如 `VirtualPage::new("/reference", "参考", html)`。虚拟页没有源键。
- 通过 `Plugin::observer` 注册 `PageObserver`，在页面通过校验后接收通知。此时尚未发布。通过 `Plugin::output` 注册 `OutputPlugin`。没有额外产物时，`generate_files` 返回 `Ok(vec![])`。返回错误会中止构建或写入。
- 钩子返回 `novel_core::plugin::PluginResult<T>`。将构建或写入错误向下转换为 `novel_core::error::NovelError`，匹配 `NovelError::Plugin` 即可读取插件名、阶段、可选的版本、语言、源键和原始错误。
- 嵌入式构建通过 `.with_standard_plugins()` 使用 CLI 的输出插件，开发分支使用工厂注册单个扩展，例如 `.plugin(MyPlugin::default)` 或 `.plugin(|| MyPlugin::new())`。每次构建都会创建新实例，后续写盘始终使用该次构建的实例。仅在需要跨构建统计等场景显式共享状态。已发布的 0.8 版直接接收插件实例。
- 两个 builder 都可以用 `.with_renderer(renderer)` 接入 `novel_core::template::TemplateRenderer` 实现。普通页面、列表和错误页均使用 `RenderContext<'_>` 传递模板数据，分页类型可从 `template::Paginator` 和 `template::PageRef` 导入。`template::MiniJinjaHook::register` 用于扩展内置 MiniJinja 后端。

## 快速开始

三行代码即可构建一个文档站点并写入磁盘:

```rust
use novel_core::{DirNovel, Novel};

let site = DirNovel::new("docs").build()?;
site.write_to("dist")?;
```

## 从 `novel.toml` 加载

如果你有一个带 `novel.toml` 配置文件的项目:

```rust
use novel_core::{DirNovel, Novel};

let site = DirNovel::load(".")?.build()?;
site.write_to_default_output()?;
```

## Builder API

通过 builder 模式以编程方式自定义站点:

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

可用的 builder 方法:

| 方法 | 描述 |
|------|------|
| `title()` | 站点标题 |
| `description()` | 站点描述 |
| `base()` | 基础 URL 路径(例如 `"/docs/"`) |
| `lang()` | 语言代码(默认 `"en"`) |
| `output_dir()` | 输出目录名 |
| `site_url()` | 用于 sitemap / RSS 的完整 URL |
| `theme()` | 替换主题配置 |
| `with_theme()` | 通过闭包修改主题配置 |
| `config()` | 替换设置并保留原内容根目录 |

### 内容根目录与作用域

构造时选择内容来源。`DirNovel::new("book/content")` 在调用 `.config(...)` 或 `.config_mut()` 后仍读取原目录。`DirNovel::load(root)` 在加载时解析一次项目配置中的 `docs_dir`。如需切换内容目录，请新建构建器。原有的 `.project_root(...)` 方法已移除。若文件嵌入需要从另一项目根目录解析，在该项目的 `novel.toml` 中设置相对的 `docs_dir`。

`EmbedNovel::<Docs>::new().config(config)` 将嵌入文件视为文档根目录的内容。版本和语言目录、集合标记、导航、公开资源路径、`data/` 文件与磁盘构建使用相同的解析规则。只有磁盘文件有绝对路径和 Git 时间。

配置中的语言和版本目录都必须包含文件，且当前版本和默认语言必须存在。当前版本的每种语言都需要可发布的首页，供根页面跳转。作用域缺失或 URL 前缀重复会在发布前中止构建。数据键同名（例如 `data/team.toml` 和 `data/team.json`）或冲突（例如 `data/team.json` 和 `data/team/member.json`）也会报错。

## `BuiltSite`

调用 `.build()` 会返回一个 `BuiltSite`,它持有所有已处理的页面,并可以按需渲染 HTML。

### 访问页面

```rust
let site = DirNovel::new("docs").build()?;

for page in site.routes() {
    println!("{}: {}", page.route_path(), page.title());
}

// 查找内容页
if let Some(page) = site.page("/guide/intro") {
    println!("Found: {}", page.title);
}
```

`routes()` 和 `route(path)` 统一提供内容页、分页列表和分类总览。查询路径应包含语言和版本前缀，省略部署前缀。`pages()` 和 `page(path)` 仅提供内容页。查询结果反映重定向等发布规则覆盖前的页面。

### 渲染单个页面

```rust
let site = DirNovel::new("docs").build()?;

// 将一个页面渲染为完整的 HTML 字符串
if let Some(page) = site.route("/posts/") {
    let html = site.render_page(page)?;
    println!("{}", html);
}

// 渲染 404 页面
let not_found_html = site.render_404()?;
```

### 静态资源

```rust
let css: &str = site.css();   // 样式表
let js: &str  = site.js();    // 客户端脚本
```

### 生成的数据

```rust
// 搜索索引(JSON)
let json: String = site.search_index_json()?;

// sitemap XML(未设置 site_url 时为 None)
if let Some(xml) = site.sitemap_xml() {
    std::fs::write("sitemap.xml", xml)?;
}

// Atom/RSS 订阅源(未设置 site_url 时为 None)
if let Some(xml) = site.feed_xml() {
    std::fs::write("feed.xml", xml)?;
}
```

### 检查发布清单

`site.publication_plan().files()` 列出相对输出路径及其所有者，包含保留的元数据路径。用 `owner("guide/index.html")` 查询文件来源，用 `contains_url_path("/guide/")` 检查站内路径。只有显式重定向可以替换页面。重复文件和文件与目录之间的冲突会使构建失败。

每次构建在通知页面观察者之前调用一次 `OutputPlugin::generate_files`。插件根据传入的站点数据生成文件，文件内容保留在内存中，供多次检查和写盘复用。`validate_manifest` 可以在渲染前拒绝整份清单。只有新版本成功安装到目标目录后才会调用 `on_published`，执行 `check_output` 时不会触发。

## 嵌入到 Web 服务器

以下是一个使用 Axum 的最小示例:

```rust title="server.rs"
use std::sync::Arc;

use axum::{Router, routing::get, extract::Path, response::Html};
use novel_core::{DirNovel, Novel};

#[tokio::main]
async fn main() {
    // 在启动时构建一次
    let site = Arc::new(DirNovel::new("docs")
        .title("My App Docs")
        .build()
        .expect("failed to build docs"));

    // 提供页面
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


### 直接集成 Salvo

在 Salvo 应用中托管 Novel 时,请启用可选的集成功能:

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

`into_salvo_router` 是可失败 API:准备生成文件时的错误会直接返回,不会创建一个
静默提供不完整产物的 router。

## 工作流对比

::: tabs
== CLI(独立)

```bash
novel build
novel dev
novel preview
```

== 库(嵌入)

```rust
let site = DirNovel::new("docs").build()?;
site.write_to("dist")?;

// 或者直接从内存中提供服务
let html = site.render_page(page)?;
```
:::

## 原地修改导航

在开发分支上，实现 `NavigationHook` 并让 `Plugin::navigation` 返回 `Some(self)`。每个作用域在添加 URL 前缀前，按注册顺序将导航和侧栏的可变引用一起传给各钩子。通过 `NavigationInputs` 可以只读方式访问页面、配置和项目根目录。以下示例通过 `.plugin(|| Alphabetical)` 注册。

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
