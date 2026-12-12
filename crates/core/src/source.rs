use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use rust_embed::Embed;
use walkdir::WalkDir;

use crate::error::{NovelError, NovelResult};

/// Storage adapters only enumerate keys and read bytes. Paths are relative
/// to the documentation root, regardless of locale and version.
pub trait Input: Send + Sync {
    fn list_files(&self) -> NovelResult<Vec<String>>;
    fn read_bytes(&self, key: &str) -> NovelResult<Vec<u8>>;
    fn root(&self) -> Option<&Path> {
        None
    }
    fn read_to_string(&self, key: &str) -> NovelResult<String> {
        let bytes = self.read_bytes(key)?;
        String::from_utf8(bytes).map_err(|error| NovelError::Data {
            file: key.into(),
            message: error.to_string(),
        })
    }
}

pub struct DirSource(pub PathBuf);

impl Input for DirSource {
    fn list_files(&self) -> NovelResult<Vec<String>> {
        if !self.0.is_dir() {
            return Err(NovelError::Config(format!(
                "Docs root directory does not exist: {}",
                self.0.display()
            )));
        }
        let mut files = Vec::new();
        for entry in WalkDir::new(&self.0) {
            let entry = entry.map_err(|error| NovelError::Data {
                file: self.0.display().to_string(),
                message: error.to_string(),
            })?;
            if !(entry.file_type().is_file()
                || (entry.file_type().is_symlink() && entry.path().is_file()))
            {
                continue;
            }
            let path = entry.path();
            let relative = path.strip_prefix(&self.0).expect("entry under docs root");
            let key = relative.to_str().ok_or_else(|| NovelError::Data {
                file: path.display().to_string(),
                message: "invalid UTF-8 file name".into(),
            })?;
            files.push(key.replace(std::path::MAIN_SEPARATOR, "/"));
        }
        Ok(files)
    }

    fn read_bytes(&self, key: &str) -> NovelResult<Vec<u8>> {
        Ok(std::fs::read(crate::util::safe_join_relative(
            &self.0, key,
        )?)?)
    }

    fn root(&self) -> Option<&Path> {
        Some(&self.0)
    }
}

pub struct EmbedSource<E>(pub PhantomData<E>);

impl<E: Embed + Send + Sync> Input for EmbedSource<E> {
    fn list_files(&self) -> NovelResult<Vec<String>> {
        Ok(E::iter().map(|key| key.into_owned()).collect())
    }

    fn read_bytes(&self, key: &str) -> NovelResult<Vec<u8>> {
        let file = E::get(key).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("File not found in embed: {key}"),
            )
        })?;
        Ok(file.data.into_owned())
    }
}

/// Scope-local keys keep collection markers, navigation and route identity
/// independent of a language's physical directory.
pub(crate) struct DocsSource<'a> {
    input: &'a dyn Input,
    pub(crate) prefix: String,
    pub files: Vec<String>,
}

impl<'a> DocsSource<'a> {
    pub fn new(input: &'a dyn Input, root: &Path, files: &[String]) -> NovelResult<Self> {
        let mut prefix = root.to_string_lossy().replace('\\', "/");
        if !prefix.is_empty() {
            prefix.push('/');
        }
        let files: Vec<_> = files
            .iter()
            .filter_map(|key| key.strip_prefix(&prefix).map(str::to_owned))
            .collect();
        if !prefix.is_empty() && files.is_empty() {
            return Err(NovelError::Config(format!(
                "Missing or empty documentation scope: {prefix}"
            )));
        }
        Ok(Self {
            input,
            prefix,
            files,
        })
    }

    pub fn read_to_string(&self, key: &str) -> NovelResult<String> {
        self.input.read_to_string(&format!("{}{key}", self.prefix))
    }

    pub fn exists(&self, key: &str) -> bool {
        self.files
            .binary_search_by(|file| file.as_str().cmp(key))
            .is_ok()
    }
}
