#![cfg(feature = "engine")]

use std::fs;

use novel_core::{DirNovel, Novel, clean_output};

fn project() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("docs")).unwrap();
    fs::write(root.path().join("docs/index.md"), "# Example").unwrap();
    root
}

#[test]
fn build_and_clean_preserve_unmanaged_files_and_known_inputs() {
    let root = project();
    for path in ["styles/input.css", "scss/main.scss"] {
        let input = root.path().join(path);
        fs::create_dir_all(input.parent().unwrap()).unwrap();
        fs::write(input, "body { color: blue; }").unwrap();
    }
    for dir in ["existing", "templates", "theme", "styles", "scss"] {
        let mut builder = DirNovel::load(root.path()).unwrap().output_dir(dir);
        let target = root.path().join(dir);
        fs::create_dir_all(&target).unwrap();
        let sentinel = target.join("doc.html");
        fs::write(&sentinel, "sentinel").unwrap();
        let config = builder.config_mut();
        config.theme.pack = Some("theme".into());
        config.theme.custom_css = Some("styles/input.css".into());
        if cfg!(feature = "sass") {
            config.sass.entries = vec![vec!["scss/main.scss".into(), "main.css".into()]];
        }
        let site = builder.build().unwrap();
        assert!(site.write_to_default_output().is_err());
        assert!(site.write_to(&target).is_err());
        assert!(clean_output(site.config(), root.path()).is_err());
        assert_eq!(fs::read_to_string(&sentinel).unwrap(), "sentinel");
    }
}

#[test]
fn ownership_is_bound_to_both_the_project_and_destination() {
    let root = project();
    let other = project();
    let site = DirNovel::load(root.path()).unwrap().build().unwrap();
    let output = root.path().join("dist");
    fs::create_dir(&output).unwrap();
    site.write_to_default_output().unwrap();
    site.write_to(&output).unwrap();
    let other_site = DirNovel::load(other.path()).unwrap().build().unwrap();
    assert!(other_site.write_to(&output).is_err());
    let moved = root.path().join("moved");
    fs::rename(&output, &moved).unwrap();
    assert!(site.write_to(&moved).is_err());
    let mut config = site.config().clone();
    config.output_dir = "moved".into();
    assert!(clean_output(&config, root.path()).is_err());
    assert!(moved.join("index.html").is_file());
    fs::rename(&moved, &output).unwrap();
    clean_output(site.config(), root.path()).unwrap();
    assert!(!output.exists());
}

#[test]
fn transaction_state_does_not_grant_ownership_of_reused_output() {
    let root = project();
    let site = DirNovel::load(root.path()).unwrap().build().unwrap();
    site.write_to_default_output().unwrap();
    let output = root.path().join("dist");
    fs::rename(&output, root.path().join("archived")).unwrap();
    fs::create_dir(&output).unwrap();
    let sentinel = output.join("notes.txt");
    fs::write(&sentinel, "unrelated").unwrap();
    assert!(site.write_to(&output).is_err());
    assert!(clean_output(site.config(), root.path()).is_err());
    assert_eq!(fs::read_to_string(sentinel).unwrap(), "unrelated");
}
