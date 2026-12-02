use std::path::Path;

use crate::model::page::RouteMeta;

/// File extensions recognised as content pages.
const CONTENT_EXTENSIONS: &[&str] = &[".md", ".typ"];

/// Check whether a file path is a supported content file.
fn is_content_file(path: &str) -> bool {
    CONTENT_EXTENSIONS.iter().any(|ext| path.ends_with(ext))
}

/// Strip the content file extension from a path string.
fn strip_content_extension(path: &str) -> &str {
    for ext in CONTENT_EXTENSIONS {
        if let Some(stripped) = path.strip_suffix(ext) {
            return stripped;
        }
    }
    path
}

/// Scan the docs source and generate route metadata for all content files.
///
/// File keys stay relative to the source scope; only disk-backed routes have a
/// physical path. Resolve a relative root once before scanning its files.
pub(crate) fn scan_routes(
    files: &[String],
    source_root: Option<&Path>,
) -> crate::error::NovelResult<Vec<RouteMeta>> {
    let source_root = source_root.map(std::path::absolute).transpose()?;
    let mut routes = Vec::new();

    for file_path in files {
        if !is_content_file(file_path) {
            continue;
        }

        let relative = file_path.replace('\\', "/");
        let route_path = file_path_to_route(Path::new(&relative));
        let page_name = Path::new(&relative)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("index")
            .to_string();

        routes.push(RouteMeta {
            route_path,
            absolute_path: source_root.as_ref().map(|root| root.join(&relative)),
            relative_path: relative,
            page_name,
            locale: None,
            version: None,
        });
    }

    // Sort routes for deterministic output
    routes.sort_by(|a, b| a.route_path.cmp(&b.route_path));

    Ok(routes)
}

/// Convert a file path to a URL route path
///
/// Examples:
/// - `guide/intro.md` -> `/guide/intro`
/// - `guide/intro.typ` -> `/guide/intro`
/// - `guide/index.md` -> `/guide/`
/// - `index.md` -> `/`
pub(crate) fn file_path_to_route(relative_path: &Path) -> String {
    let path_str = relative_path.to_string_lossy().replace('\\', "/");

    let without_ext = strip_content_extension(&path_str);

    if without_ext == "index" {
        "/".to_string()
    } else if let Some(stripped) = without_ext.strip_suffix("/index") {
        format!("/{}/", stripped)
    } else {
        format!("/{}", without_ext)
    }
}

/// Resolve each public input asset against its configured output scope. The
/// source directory name can differ from a locale code or version prefix.
pub(crate) fn static_asset_routes(
    source: &dyn crate::source::DocsSource,
    scopes: &[crate::scope::RenderScope],
) -> Vec<(String, String)> {
    let mut routes = Vec::new();
    for file in source.list_files() {
        let source = Path::new(&file);
        let matches = scopes.iter().filter_map(|scope| {
            source
                .strip_prefix(&scope.source_dir)
                .ok()
                .map(|local| (scope, local))
        });
        let mut matched = false;
        for (scope, local) in matches {
            matched = true;
            let local = local.to_string_lossy().replace('\\', "/");
            if crate::util::is_public_static_asset(&local) {
                let route = crate::scope::prefix_route(&scope.prefix, &format!("/{local}"));
                routes.push((file.clone(), route.trim_start_matches('/').to_string()));
            }
        }
        if !matched && crate::util::is_public_static_asset(&file) {
            routes.push((file.clone(), file));
        }
    }
    routes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_key_url_and_disk_path_keep_distinct_meanings() {
        let keys = vec!["guide/index.md".to_owned()];
        let root = Path::new("content/zh");
        let disk = scan_routes(&keys, Some(root)).unwrap().pop().unwrap();
        let embedded = scan_routes(&keys, None).unwrap().pop().unwrap();
        assert_eq!(disk.route_path, "/guide/");
        assert_eq!(disk.relative_path, "guide/index.md");
        assert_eq!(embedded.route_path, disk.route_path);
        assert_eq!(embedded.relative_path, disk.relative_path);
        assert_eq!(
            disk.absolute_path,
            Some(std::path::absolute(root).unwrap().join("guide/index.md"))
        );
        assert_eq!(embedded.absolute_path, None);
    }

    #[test]
    fn test_file_path_to_route() {
        assert_eq!(file_path_to_route(Path::new("index.md")), "/");
        assert_eq!(file_path_to_route(Path::new("guide/index.md")), "/guide/");
        assert_eq!(
            file_path_to_route(Path::new("guide/intro.md")),
            "/guide/intro"
        );
        assert_eq!(
            file_path_to_route(Path::new("guide/getting-started.md")),
            "/guide/getting-started"
        );
    }

    #[test]
    fn test_typst_file_path_to_route() {
        assert_eq!(file_path_to_route(Path::new("index.typ")), "/");
        assert_eq!(file_path_to_route(Path::new("guide/index.typ")), "/guide/");
        assert_eq!(
            file_path_to_route(Path::new("guide/intro.typ")),
            "/guide/intro"
        );
    }

    #[test]
    fn test_is_content_file() {
        assert!(is_content_file("index.md"));
        assert!(is_content_file("guide/intro.typ"));
        assert!(!is_content_file("image.png"));
        assert!(!is_content_file("style.css"));
    }
}
