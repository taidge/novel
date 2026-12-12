use novel_core::config::SiteConfig;
use novel_core::model::content::{CollectionConfig, FrontMatter};

#[test]
fn configuration_and_content_reject_typos_but_accept_explicit_extensions() {
    for input in [
        "tittle = 'oops'",
        "[theme]\ndark_mod = true",
        "[images]\nquality = 82",
        "[images]\nsizes = [0]",
        "[sass]\nentries = [['main.scss']]",
        "[sass]\nentries = [['main.scss', ' ']]",
        "[sass]\nentries = [['a', 'b', 'c']]",
    ] {
        assert!(SiteConfig::from_toml(input).is_err(), "{input}");
    }
    SiteConfig::from_toml("[plugins.demo]\ncustom = true").unwrap();
    assert!(toml::from_str::<CollectionConfig>("layot = 'doc'").is_err());
    assert!(
        serde_json::from_str::<FrontMatter>(r#"{"hero":{"name":"Test","tittle":"bad"}}"#).is_err()
    );
    let fields: FrontMatter = serde_json::from_str(r#"{"extra":{"custom":true}}"#).unwrap();
    assert_eq!(fields.extra["custom"], true);
}

#[cfg(feature = "engine")]
mod build {
    use std::fs;

    use novel_core::{DirNovel, Novel};

    #[test]
    fn errors_identify_the_input_before_publication() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let docs = root.join("docs");
        fs::create_dir(&docs).unwrap();
        fs::write(
            docs.join("index.md"),
            "---\ndraff: true\n---\n# Unpublished",
        )
        .unwrap();
        let err = DirNovel::new(&docs).build().err().unwrap().to_string();
        assert!(err.contains("index.md") && err.contains("draff"), "{err}");

        fs::write(docs.join("index.md"), "# Hello").unwrap();
        fs::write(root.join("novel.toml"), "[sass]\nentries = [['main.scss']]").unwrap();
        let err = DirNovel::load(root).err().unwrap().to_string();
        assert!(
            err.contains("novel.toml") && err.contains("sass.entries[0]"),
            "{err}"
        );

        let mut builder = DirNovel::new(&docs);
        builder
            .config_mut()
            .sass
            .entries
            .push(vec!["main.scss".into()]);
        let err = builder.build().err().unwrap().to_string();
        assert!(err.contains("sass.entries[0]"), "{err}");
        assert!(!root.join("dist").exists());
    }

    #[cfg(not(feature = "sass"))]
    #[test]
    fn configured_sass_requires_compiler_support() {
        let project = tempfile::tempdir().unwrap();
        let mut builder = DirNovel::new(project.path());
        builder
            .config_mut()
            .sass
            .entries
            .push(vec!["a.scss".into(), "a.css".into()]);
        let err = builder.build().err().unwrap().to_string();
        assert!(err.contains("sass feature"), "{err}");
    }

    #[cfg(feature = "images")]
    #[test]
    fn image_set_lists_only_generated_widths_once() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let docs = root.join("docs");
        let output = root.join("dist");
        fs::create_dir_all(docs.join("photos")).unwrap();
        fs::create_dir(root.join("templates")).unwrap();
        fs::write(docs.join("index.md"), "# Hello").unwrap();
        image::RgbImage::new(4, 1)
            .save(docs.join("photos/cover.PNG"))
            .unwrap();
        fs::write(root.join("templates/doc.html"),
            "{{ image_set('/photos/cover.PNG', [2, 3, 4, 8])|safe }}|{{ image_set('missing.png', [2])|safe }}").unwrap();
        let mut builder = DirNovel::new(&docs).base("/manual/");
        builder.config_mut().images.sizes = vec![1, 2, 2, 4, 8];
        builder.build().unwrap().write_to(&output).unwrap();
        let html = fs::read_to_string(output.join("index.html")).unwrap();
        assert_eq!(html, "/manual/_resized/photos/cover-2.png 2w|");
        assert_eq!(
            image::image_dimensions(output.join("_resized/photos/cover-2.png")).unwrap(),
            (2, 1)
        );
        assert!(!output.join("_resized/photos/cover-8.png").exists());
    }
}
