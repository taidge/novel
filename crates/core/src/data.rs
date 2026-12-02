//! Data file loading. Reads `<docs_root>/data/**/*.{toml,json}` into a nested
//! JSON value keyed by file stem (and subdirectory). Made available to
//! templates via `site_data` in the render context.

use std::path::Path;

use serde_json::{Map, Value};
use walkdir::WalkDir;

use crate::error::{NovelError, NovelResult};

/// Load all data files under `<docs_root>/data/`. Returns a JSON object
/// where keys are file stems (subdirectories nest deeper).
///
/// Missing `data/` directory is not an error — returns an empty object.
pub fn load_data(docs_root: &Path) -> NovelResult<Value> {
    let data_dir = docs_root.join("data");
    if !data_dir.is_dir() {
        return Ok(Value::Object(Map::new()));
    }

    let mut root = Map::new();
    for entry in WalkDir::new(&data_dir) {
        let entry = entry.map_err(|error| NovelError::Data {
            file: data_dir.display().to_string(),
            message: error.to_string(),
        })?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let value: Value = match ext {
            "toml" => {
                let s = std::fs::read_to_string(path)?;
                let v: toml::Value = toml::from_str(&s).map_err(|e| NovelError::Data {
                    file: path.display().to_string(),
                    message: e.to_string(),
                })?;
                serde_json::to_value(v).map_err(|e| NovelError::Data {
                    file: path.display().to_string(),
                    message: e.to_string(),
                })?
            }
            "json" => {
                let s = std::fs::read_to_string(path)?;
                serde_json::from_str(&s).map_err(|e| NovelError::Data {
                    file: path.display().to_string(),
                    message: e.to_string(),
                })?
            }
            _ => continue,
        };

        // Build nested key path from path relative to data_dir
        let rel = path.strip_prefix(&data_dir).unwrap_or(path);
        let mut segments: Vec<String> = rel
            .components()
            .filter_map(|c| c.as_os_str().to_str().map(String::from))
            .collect();
        if let Some(last) = segments.last_mut() {
            // strip extension
            if let Some(stem) = Path::new(last).file_stem().and_then(|s| s.to_str()) {
                *last = stem.to_string();
            }
        }
        insert_nested(&mut root, &segments, value);
    }
    Ok(Value::Object(root))
}

fn insert_nested(map: &mut Map<String, Value>, keys: &[String], value: Value) {
    if keys.is_empty() {
        return;
    }
    if keys.len() == 1 {
        map.insert(keys[0].clone(), value);
        return;
    }
    let entry = map
        .entry(keys[0].clone())
        .or_insert_with(|| Value::Object(Map::new()));
    if let Value::Object(inner) = entry {
        insert_nested(inner, &keys[1..], value);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::load_data;

    struct TestDocs {
        root: PathBuf,
    }

    impl TestDocs {
        fn new() -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock should be after unix epoch")
                .as_nanos();
            let root = std::env::temp_dir()
                .join(format!("novel-data-test-{}-{unique}", std::process::id()));
            fs::create_dir_all(root.join("data")).expect("failed to create test data directory");
            Self { root }
        }
    }

    impl Drop for TestDocs {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn malformed_data_file_returns_its_path() {
        let docs = TestDocs::new();
        let file = docs.root.join("data").join("broken.toml");
        fs::write(&file, "value = [unterminated").expect("failed to write invalid test data");

        let error = load_data(&docs.root).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("broken.toml"));
        assert!(message.contains("Data file"));
    }
}
