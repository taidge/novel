#![cfg(feature = "engine")]

use std::fs;
use std::path::Path;

use novel_core::config::SiteConfig;
use novel_core::error::NovelResult;
use novel_core::project::scope_dir;
use novel_core::template::{RenderContext, TemplateRenderer};
use novel_core::{DirNovel, EmbedNovel, Novel};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "tests/fixtures/scoped/"]
struct Embedded;

const CONFIG: &str = r#"
[versions]
current = "new"
[[versions.items]]
code = "new"
dir = "current"
[[versions.items]]
code = "v1"
dir = "older"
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
"#;

struct DataRenderer;
impl TemplateRenderer for DataRenderer {
    fn render(&self, name: &str, ctx: &RenderContext<'_>) -> NovelResult<String> {
        Ok(format!(
            "{name}: {} {}",
            ctx.site.lang,
            ctx.site_data.unwrap()["author"]["name"].as_str().unwrap()
        ))
    }
}

#[test]
fn disk_and_embed_share_scope_routes_metadata_assets_and_data() {
    let cfg = SiteConfig::from_toml(CONFIG).unwrap();
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/scoped");
    let disk = DirNovel::new(&docs)
        .config(cfg.clone())
        .with_renderer(DataRenderer)
        .build()
        .unwrap();
    let embedded = EmbedNovel::<Embedded>::new()
        .config(cfg)
        .with_renderer(DataRenderer)
        .build()
        .unwrap();
    let tmp = tempfile::tempdir().unwrap();

    let routes = |s: &novel_core::BuiltSite| {
        s.pages()
            .iter()
            .map(|p| p.route.route_path.clone())
            .chain(s.generated_route_paths().map(str::to_owned))
            .collect::<Vec<_>>()
    };
    assert_eq!(routes(&disk), routes(&embedded));
    for (label, site) in [("disk", disk), ("embedded", embedded)] {
        assert!(site.dead_links().is_empty(), "{:?}", site.dead_links());
        assert!(site.generated_route_paths().any(|r| r == "/v1/zh/posts/"));
        let page = site.page("/v1/zh/posts/note").unwrap();
        assert_eq!(page.route.relative_path, "posts/note.md");
        assert_eq!(page.route.locale.as_deref(), Some("zh"));
        assert_eq!(page.route.version.as_deref(), Some("v1"));
        assert_eq!(page.route.absolute_path.is_some(), label == "disk");
        assert_eq!(page.translations.len(), 2);
        assert_eq!(page.version_links.len(), 2);
        assert_eq!(site.render_page(page).unwrap(), "blog.html: zh Kai");
        let output = tmp.path().join(label);
        site.write_to(&output).unwrap();
        assert!(output.join("en/sample.txt").is_file());
        assert!(!output.join("current/english/sample.txt").exists());
        assert!(!output.join("data/author.json").exists());
        assert!(output.join("v1/zh/posts/index.html").is_file());
        assert!(
            fs::read_to_string(output.join("index.html"))
                .unwrap()
                .contains("/en/")
        );
    }
}

#[test]
fn source_identity_is_fixed_when_replacing_settings() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    for name in ["docs", "content"] {
        fs::create_dir(root.join(name)).unwrap();
        fs::write(root.join(name).join("index.md"), format!("# {name}")).unwrap();
    }
    let mut builder = DirNovel::new(root.join("content")).config(SiteConfig::default());
    assert_eq!(builder.current_config().docs_dir, "content");
    builder.config_mut().docs_dir = "docs".into();
    let site = builder.build().unwrap();
    assert_eq!(site.page("/").unwrap().title, "content");
    assert_eq!(site.config().docs_dir, "content");
}

#[test]
fn resolve_scope_selectors_and_reject_ambiguous_or_invalid_config() {
    let cfg = SiteConfig::from_toml(CONFIG).unwrap();
    assert_eq!(
        scope_dir(&cfg, None, None).unwrap(),
        Path::new("current/english")
    );
    assert_eq!(
        scope_dir(&cfg, Some("zh"), Some("v1")).unwrap(),
        Path::new("older/chinese")
    );
    assert!(scope_dir(&cfg, Some("es"), None).is_err());
    assert!(scope_dir(&cfg, None, Some("oldest")).is_err());
    assert_eq!(
        scope_dir(&SiteConfig::default(), None, None).unwrap(),
        Path::new("")
    );
    for invalid in [
        CONFIG.replace("default_locale = \"en\"", "default_locale = \"other\""),
        CONFIG.replace("current = \"new\"", "current = \"other\""),
        CONFIG.replace("code = \"zh\"", "code = \"en\""),
        CONFIG.replace("code = \"v1\"", "code = \"new\""),
        CONFIG.replace("dir = \"older\"", "dir = \"older\"\npath = \"/\""),
        CONFIG.replace("dir = \"older\"", "dir = \"../outside\""),
    ] {
        let config = SiteConfig::from_toml(&invalid).unwrap();
        assert!(scope_dir(&config, None, None).is_err(), "{invalid}");
    }
}

#[test]
fn missing_scope_or_unpublished_locale_home_cannot_replace_previous_site() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let docs = root.join("docs");
    let config = CONFIG.split_once("[i18n]").unwrap().1;
    fs::write(root.join("novel.toml"), format!("[i18n]{config}")).unwrap();
    for dir in ["english", "chinese"] {
        fs::create_dir_all(docs.join(dir)).unwrap();
        fs::write(docs.join(dir).join("index.md"), "# Home").unwrap();
    }
    let mut builder = DirNovel::load(root).unwrap();
    builder.build().unwrap().write_to_default_output().unwrap();
    let home = root.join("dist/zh/index.html");
    let previous = fs::read(&home).unwrap();
    let source = docs.join("chinese/index.md");
    fs::write(&source, "---\ndraft: true\n---\n# Unpublished").unwrap();
    assert!(builder.build().err().unwrap().to_string().contains("/zh/"));
    fs::remove_file(source).unwrap();
    assert!(
        builder
            .build()
            .err()
            .unwrap()
            .to_string()
            .contains("chinese")
    );
    assert_eq!(fs::read(home).unwrap(), previous);
    let invalid = SiteConfig::from_toml(&CONFIG.replace("chinese", "missing")).unwrap();
    assert!(
        EmbedNovel::<Embedded>::new()
            .config(invalid)
            .build()
            .err()
            .unwrap()
            .to_string()
            .contains("missing")
    );
}

#[test]
fn data_keys_have_a_single_owner_independent_of_creation_order() {
    for pair in [
        ["team.toml", "team.json"],
        ["team.json", "team/member.json"],
    ] {
        for order in [pair, [pair[1], pair[0]]] {
            let tmp = tempfile::tempdir().unwrap();
            let data = tmp.path().join("data");
            for file in order {
                let path = data.join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, if file.ends_with("toml") { "a=1" } else { "1" }).unwrap();
            }
            let err = novel_core::data::load_data(tmp.path())
                .unwrap_err()
                .to_string();
            for file in pair {
                assert!(err.contains(file), "{err}");
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn regular_file_symlinks_are_published_without_following_directory_links() {
    let root = tempfile::tempdir().unwrap();
    let docs = root.path().join("docs");
    fs::create_dir(&docs).unwrap();
    fs::write(root.path().join("text"), "# Test").unwrap();
    for name in ["index.md", "sample.txt"] {
        std::os::unix::fs::symlink("../text", docs.join(name)).unwrap();
    }
    std::os::unix::fs::symlink(".", docs.join("cycle")).unwrap();
    let out = root.path().join("dist");
    DirNovel::new(&docs)
        .build()
        .unwrap()
        .write_to(&out)
        .unwrap();
    assert!(out.join("index.html").is_file());
    assert_eq!(
        fs::read_to_string(out.join("sample.txt")).unwrap(),
        "# Test"
    );
}
