//! Data file loading. Reads `<docs_root>/data/**/*.{toml,json}` into a nested
//! JSON value keyed by file stem (and subdirectory). Made available to
//! templates via `site_data` in the render context.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value};

use crate::error::{NovelError, NovelResult};
use crate::source::{DirSource, Input};

/// Load all data files under `<docs_root>/data/`. Returns a JSON object
/// where keys are file stems (subdirectories nest deeper).
///
/// Missing `data/` directory is not an error — returns an empty object.
pub fn load_data(docs_root: &Path) -> NovelResult<Value> {
    let data_dir = docs_root.join("data");
    if !data_dir.is_dir() {
        return Ok(Value::Object(Map::new()));
    }

    let source = DirSource(data_dir);
    let files = source
        .list_files()?
        .into_iter()
        .map(|key| format!("data/{key}"))
        .collect::<Vec<_>>();
    load_source_data(&DirSource(docs_root.to_owned()), &files)
}

/// Resolve ownership before parsing values. A scalar or object loaded from a
/// file owns its entire subtree, independent of the underlying storage order.
pub(crate) fn load_source_data(source: &dyn Input, files: &[String]) -> NovelResult<Value> {
    let mut keys = BTreeMap::new();
    for file in files {
        let Some(relative) = file.strip_prefix("data/") else {
            continue;
        };
        let Some((key, "toml" | "json")) = relative.rsplit_once('.') else {
            continue;
        };
        if let Some(previous) = keys.insert(key, file) {
            return Err(collision(file, previous));
        }
    }

    let mut root = Map::new();
    for (key, file) in &keys {
        for (end, _) in key.match_indices('/') {
            if let Some(owner) = keys.get(&key[..end]) {
                return Err(collision(file, owner));
            }
        }
        let raw = source.read_to_string(file)?;
        let value = if file.ends_with(".toml") {
            let value: toml::Value =
                toml::from_str(&raw).map_err(|error: toml::de::Error| NovelError::Data {
                    file: file.to_string(),
                    message: error.to_string(),
                })?;
            serde_json::to_value(value)
        } else {
            serde_json::from_str(&raw)
        }
        .map_err(|error| NovelError::Data {
            file: file.to_string(),
            message: error.to_string(),
        })?;

        let mut parent = &mut root;
        let mut parts = key.split('/').peekable();
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                parent.insert(part.into(), value);
                break;
            }
            parent = parent
                .entry(part)
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .expect("ancestor key conflicts already checked");
        }
    }
    Ok(Value::Object(root))
}

fn collision(file: &str, previous: &str) -> NovelError {
    NovelError::Data {
        file: file.into(),
        message: format!("conflicting site data key with {previous}"),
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
