use novel_core::config::SiteConfig;
use novel_core::model::content::{CollectionConfig, CollectionSortKey, FrontMatter, SortOrder};
use novel_core::model::navigation::MetaEntry;
use novel_core::model::search::SearchIndexEntry;

#[test]
fn authoring_models_are_available_without_an_engine() {
    let site = SiteConfig::from_toml("title = 'Handbook'").unwrap();
    assert_eq!(site.title, "Handbook");

    let collection: CollectionConfig =
        toml::from_str("sort_by = 'weight'\norder = 'asc'\nper_page = 10").unwrap();
    assert!(matches!(collection.sort_by, CollectionSortKey::Weight));
    assert!(matches!(collection.order, SortOrder::Asc));
    assert_eq!(collection.per_page, Some(10));
    assert_eq!(collection.layout, "blog");

    let metadata: Vec<MetaEntry> = serde_json::from_str(
        r#"["intro", {"text":"Tutorials","collapsed":true,"items":["setup"]}]"#,
    )
    .unwrap();
    assert!(matches!(&metadata[0], MetaEntry::Simple(key) if key == "intro"));
    assert!(matches!(
        &metadata[1],
        MetaEntry::Object { collapsed: Some(true), items: Some(items), .. }
            if matches!(&items[..], [MetaEntry::Simple(key)] if key == "setup")
    ));

    let header: FrontMatter =
        serde_json::from_value(serde_json::json!({"title":"Setup", "draft":true})).unwrap();
    assert_eq!(header.title.as_deref(), Some("Setup"));
    assert!(header.draft);
}

#[cfg(feature = "engine")]
#[test]
fn front_matter_accepts_the_yaml_used_in_markdown_documents() {
    let parsed = gray_matter::Matter::<gray_matter::engine::YAML>::new()
        .parse::<FrontMatter>("---\ntitle: Setup\nweight: 3\n---\nBody")
        .unwrap();
    let header = parsed.data.unwrap();
    assert_eq!(header.title.as_deref(), Some("Setup"));
    assert_eq!(header.weight, Some(3));
}

#[test]
fn search_records_keep_the_browser_json_shape() {
    let record = serde_json::json!({
        "route_path": "/guide", "title": "Guide", "description": "Get started",
        "content": "Guide introduction",
        "sections": [{"anchor":"setup","heading":"Setup","content":"Install"}]
    });
    let entry: SearchIndexEntry = serde_json::from_value(record.clone()).unwrap();
    assert_eq!(serde_json::to_value(entry).unwrap(), record);
}

#[cfg(feature = "engine")]
#[test]
fn indexed_heading_keeps_image_alt_text() {
    use novel_core::{DirNovel, Novel};
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("index.md"),
        "# Home\n\n## ![Kubernetes](logo.svg)",
    )
    .unwrap();
    let site = DirNovel::new(root.path()).build().unwrap();
    let data: serde_json::Value = serde_json::from_str(&site.search_index_json().unwrap()).unwrap();
    assert_eq!(data[0]["sections"][0]["heading"], "Kubernetes");
}
