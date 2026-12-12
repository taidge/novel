use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

use anyhow::Result;
use gray_matter::Matter;
use gray_matter::engine::YAML;
use regex::Regex;
use slug::slugify;

use crate::frontmatter::validate_frontmatter;
use crate::model::content::FrontMatter;
use crate::model::page::{RouteMeta, TocItem};
use crate::plugin::ParsedPage;

// Compile-time regex constants used by the helpers below. Declared here so
// they're built exactly once per process instead of once per .typ file.
static HEADING_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<(h[1-6])([^>]*)>(.*?)</h[1-6]>").expect("valid regex"));
static TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").expect("valid regex"));
static ID_ATTR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"id="([^"]*)""#).expect("valid regex"));
static TOC_HEADING_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)<h([2-4])\s+id="([^"]*)"[^>]*>(.*?)</h[2-4]>"#).expect("valid regex")
});
static FIRST_H1_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<h1[^>]*>(.*?)</h1>").expect("valid regex"));

/// Typst document processor — compiles `.typ` files to HTML via the `typst` CLI.
pub struct TypstProcessor {
    docs_root: std::path::PathBuf,
}

impl TypstProcessor {
    pub fn new(docs_root: &Path) -> Self {
        Self {
            docs_root: docs_root.to_path_buf(),
        }
    }

    /// Check whether the `typst` CLI is available on PATH.
    pub fn is_available() -> bool {
        Command::new("typst")
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    /// Process a `.typ` file into [`ParsedPage`].
    pub fn process_file(&self, raw_content: &str, route: RouteMeta) -> Result<ParsedPage> {
        // 1. Extract YAML frontmatter from leading `//` comments
        let (frontmatter, _body) = parse_typst_frontmatter(raw_content, &route.relative_path)?;
        validate_frontmatter(&frontmatter, &route.relative_path)?;

        // 2. Compile to HTML via the `typst` CLI
        let abs_path = self.docs_root.join(&route.relative_path);
        let raw_html = compile_to_html(&abs_path, &self.docs_root)?;

        // 3. Extract body content, add heading anchors
        let body = extract_body_content(&raw_html);
        let content_html = add_heading_anchors(&body);

        // 4. Build TOC from headings
        let toc = extract_toc(&content_html);
        let first_h1 = extract_first_h1(&content_html);

        // 5. Determine title
        let title = frontmatter
            .title
            .clone()
            .or(first_h1)
            .or_else(|| toc.first().map(|t| t.text.clone()))
            .unwrap_or_else(|| route.page_name.clone());

        let description = frontmatter.description.clone().unwrap_or_default();

        Ok(ParsedPage {
            markdown_source: None,
            embedded_files: Vec::new(),
            route,
            title,
            description,
            content_html,
            toc,
            frontmatter,
            summary_html: None,
        })
    }
}

// ---------------------------------------------------------------------------
// Frontmatter parsing
// ---------------------------------------------------------------------------

/// Parse YAML frontmatter from `//` comment blocks at the top of a `.typ` file.
///
/// ```typst
/// // ---
/// // title: My Page
/// // description: A page written in Typst
/// // ---
///
/// = Heading
/// Some content…
/// ```
fn parse_typst_frontmatter(content: &str, source: &str) -> Result<(FrontMatter, String)> {
    let mut yaml_lines: Vec<&str> = Vec::new();
    let mut in_frontmatter = false;
    let mut found_end = false;
    let mut body_byte_offset: usize = 0;

    for segment in content.split_inclusive('\n') {
        let line = segment.strip_suffix('\n').unwrap_or(segment);
        let line = line.strip_suffix('\r').unwrap_or(line);
        let trimmed = line.trim();
        let line_len = segment.len();

        if !in_frontmatter {
            if trimmed == "// ---" {
                in_frontmatter = true;
                body_byte_offset += line_len;
                continue;
            } else if trimmed.is_empty() {
                body_byte_offset += line_len;
                continue;
            } else {
                // No frontmatter found — the whole file is body
                break;
            }
        }

        body_byte_offset += line_len;

        if trimmed == "// ---" {
            found_end = true;
            break;
        }

        // Strip the leading `// ` or `//`
        if let Some(rest) = trimmed.strip_prefix("// ") {
            yaml_lines.push(rest);
        } else if let Some(rest) = trimmed.strip_prefix("//") {
            yaml_lines.push(rest);
        }
    }

    if in_frontmatter && !found_end {
        anyhow::bail!("Unclosed Typst frontmatter in {source}: expected a closing `// ---`");
    }
    if !in_frontmatter {
        return Ok((FrontMatter::default(), content.to_string()));
    }

    // Build a synthetic markdown-style frontmatter string so we can reuse
    // gray_matter for parsing.
    let yaml_content = yaml_lines.join("\n");
    let synthetic = format!("---\n{}\n---\n", yaml_content);

    let matter = Matter::<YAML>::new();
    let parsed = matter
        .parse::<gray_matter::Pod>(&synthetic)
        .map_err(|error| anyhow::anyhow!("Invalid Typst YAML frontmatter in {source}: {error}"))?;
    let frontmatter: FrontMatter = match parsed.data {
        Some(data) => data.deserialize().map_err(|error| {
            anyhow::anyhow!("Invalid Typst frontmatter fields in {source}: {error}")
        })?,
        None => FrontMatter::default(),
    };

    let body = if body_byte_offset < content.len() {
        content[body_byte_offset..].to_string()
    } else {
        String::new()
    };

    Ok((frontmatter, body))
}

// ---------------------------------------------------------------------------
// Compilation
// ---------------------------------------------------------------------------

/// Compile a `.typ` file to HTML using the `typst` CLI.
fn compile_to_html(file_path: &Path, root: &Path) -> Result<String> {
    // Ask Typst to emit HTML to this invocation's own stdout. Concurrent
    // builds of the same source must not share an output file.
    let output = Command::new("typst")
        .args([
            "compile",
            "--features",
            "html",
            "--format",
            "html",
            "--root",
        ])
        .arg(root)
        .arg(file_path)
        .arg("-")
        .output()
        .map_err(|e| {
            anyhow::anyhow!(
                "Failed to run `typst` — is it installed and on PATH? ({})",
                e
            )
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!(
            "typst compile failed for {}: {}",
            file_path.display(),
            stderr
        );
    }

    Ok(String::from_utf8(output.stdout)?)
}

// ---------------------------------------------------------------------------
// HTML post-processing
// ---------------------------------------------------------------------------

/// Extract the content between `<body>` and `</body>` tags.
/// Falls back to the full string if no body tags are found.
fn extract_body_content(html: &str) -> String {
    if let Some(body_start) = html.find("<body")
        && let Some(tag_end) = html[body_start..].find('>')
    {
        let content_start = body_start + tag_end + 1;
        if let Some(body_end) = html.find("</body>") {
            return html[content_start..body_end].trim().to_string();
        }
    }
    html.to_string()
}

/// Add anchor IDs and `#` links to headings (h1–h6) in the HTML.
fn add_heading_anchors(html: &str) -> String {
    HEADING_RE
        .replace_all(html, |caps: &regex::Captures| {
            let tag = &caps[1];
            let attrs = &caps[2];
            let inner = &caps[3];

            // Reuse existing id if present, otherwise generate from text
            let id = ID_ATTR_RE
                .captures(attrs)
                .map(|c| c[1].to_string())
                .unwrap_or_else(|| {
                    let text = TAG_RE.replace_all(inner, "");
                    slugify(text.trim())
                });

            format!(
                "<{tag} id=\"{id}\">{inner} <a class=\"header-anchor\" href=\"#{id}\">#</a></{tag}>"
            )
        })
        .to_string()
}

/// Extract a table-of-contents from h2–h4 headings in the HTML.
fn extract_toc(html: &str) -> Vec<TocItem> {
    TOC_HEADING_RE
        .captures_iter(html)
        .map(|caps| {
            // Safe: the [2-4] character class in the regex guarantees a single digit.
            let depth: u32 = caps[1].parse().expect("regex guarantees digit");
            let id = caps[2].to_string();
            let text = TAG_RE.replace_all(&caps[3], "").trim().to_string();
            TocItem { id, text, depth }
        })
        .collect()
}

/// Extract the text of the first `<h1>` in the HTML, if any.
fn extract_first_h1(html: &str) -> Option<String> {
    FIRST_H1_RE
        .captures(html)
        .map(|caps| TAG_RE.replace_all(&caps[1], "").trim().to_string())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_typst_source_fails_instead_of_dropping_pages() {
        use crate::{EmbedNovel, Novel};

        #[derive(rust_embed::Embed)]
        #[folder = "tests/fixtures/typst/"]
        struct Docs;
        let error = EmbedNovel::<Docs>::new().build().err().unwrap();
        assert!(error.to_string().contains("intro.typ"));
        assert!(error.to_string().contains("filesystem source"));
    }

    #[test]
    fn concurrent_compilations_read_their_own_output() {
        if !TypstProcessor::is_available() {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("page.typ");
        std::fs::write(&file, "= Example").unwrap();
        std::thread::scope(|threads| {
            for _ in 0..2 {
                threads.spawn(|| {
                    let html = compile_to_html(&file, root.path()).unwrap();
                    assert!(html.contains("Example"));
                });
            }
        });
        std::fs::write(&file, "#unknown_function()").unwrap();
        assert!(compile_to_html(&file, root.path()).is_err());
    }

    #[test]
    fn test_parse_typst_frontmatter() {
        let content = "// ---\n// title: Hello\n// description: World\n// ---\n\n= Heading\n";
        let (fm, body) = parse_typst_frontmatter(content, "test.typ").unwrap();
        assert_eq!(fm.title.as_deref(), Some("Hello"));
        assert_eq!(fm.description.as_deref(), Some("World"));
        assert!(body.contains("= Heading"));
    }

    #[test]
    fn test_parse_typst_frontmatter_missing() {
        let content = "= Just a heading\nSome text.\n";
        let (fm, body) = parse_typst_frontmatter(content, "test.typ").unwrap();
        assert!(fm.title.is_none());
        assert_eq!(body, content);
    }

    #[test]
    fn test_parse_typst_frontmatter_fails_closed() {
        let malformed = "// ---\n// title: [unterminated\n// ---\n= Heading\n";
        assert!(parse_typst_frontmatter(malformed, "bad.typ").is_err());

        let wrong_type = "// ---\n// draft: [not, boolean]\n// ---\n= Heading\n";
        assert!(parse_typst_frontmatter(wrong_type, "bad.typ").is_err());

        let unclosed = "// ---\n// draft: true\n= Heading\n";
        let error = parse_typst_frontmatter(unclosed, "bad.typ").unwrap_err();
        assert!(error.to_string().contains("Unclosed Typst frontmatter"));
    }

    #[test]
    fn test_extract_body_content() {
        let html = r#"<!DOCTYPE html><html><head></head><body><p>Hello</p></body></html>"#;
        assert_eq!(extract_body_content(html), "<p>Hello</p>");
    }

    #[test]
    fn test_add_heading_anchors() {
        let html = "<h2>Getting Started</h2><p>text</p>";
        let result = add_heading_anchors(html);
        assert!(result.contains("id=\"getting-started\""));
        assert!(result.contains("href=\"#getting-started\""));
    }

    #[test]
    fn test_extract_toc() {
        let html = r#"<h1 id="title">Title</h1><h2 id="intro">Intro</h2><h3 id="sub">Sub</h3>"#;
        let toc = extract_toc(html);
        assert_eq!(toc.len(), 2);
        assert_eq!(toc[0].id, "intro");
        assert_eq!(toc[0].depth, 2);
        assert_eq!(toc[1].id, "sub");
        assert_eq!(toc[1].depth, 3);
    }
}
