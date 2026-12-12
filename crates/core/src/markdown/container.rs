use std::sync::LazyLock;

use pulldown_cmark::{Event, Parser, Tag};
use regex::Regex;

use crate::plugin::ContainerDirective;
use crate::util::html_escape;

// Compile-time regex constants. `open_re` has to stay dynamic because the
// directive set depends on plugins, but the others are fixed.
static CLOSE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^:::$").expect("valid regex"));
static TAB_HEADER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^==\s+(.+)$").expect("valid regex"));
static BADGE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{badge:(tip|info|warning|danger|note)\|([^}]+)\}").expect("valid regex")
});

/// Container directive types
#[derive(Debug, Clone, PartialEq)]
pub enum ContainerType {
    Tip,
    Warning,
    Danger,
    Info,
    Note,
    Details,
    Tabs,
    Steps,
}

impl ContainerType {
    pub fn css_class(&self) -> &'static str {
        match self {
            Self::Tip => "tip",
            Self::Warning => "warning",
            Self::Danger => "danger",
            Self::Info => "info",
            Self::Note => "note",
            Self::Details => "details",
            Self::Tabs => "tabs",
            Self::Steps => "steps",
        }
    }

    pub fn default_title(&self) -> &'static str {
        match self {
            Self::Tip => "TIP",
            Self::Warning => "WARNING",
            Self::Danger => "DANGER",
            Self::Info => "INFO",
            Self::Note => "NOTE",
            Self::Details => "Details",
            Self::Tabs => "",
            Self::Steps => "",
        }
    }

    fn from_str(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "tip" => Some(Self::Tip),
            "warning" | "caution" => Some(Self::Warning),
            "danger" => Some(Self::Danger),
            "info" => Some(Self::Info),
            "note" => Some(Self::Note),
            "details" => Some(Self::Details),
            "tabs" => Some(Self::Tabs),
            "steps" => Some(Self::Steps),
            _ => None,
        }
    }
}

/// Pre-process container directives in markdown before parsing.
///
/// Transforms:
/// ```text
/// ::: tip Custom Title
/// Content here
/// :::
/// ```
///
/// Into HTML div blocks that pulldown-cmark will pass through:
/// ```html
/// <div class="container tip">
/// <div class="container-title">Custom Title</div>
///
/// Content here
///
/// </div>
/// ```
///
/// Also supports:
/// - `::: tabs` with `== Tab Title` separators
/// - `::: steps` wrapping numbered content
/// - Custom directives provided by plugins via `custom_directives`
pub fn preprocess_containers(
    input: &str,
    custom_directives: &[Box<dyn ContainerDirective>],
) -> String {
    if !input.contains(":::") && !input.contains("{badge:") {
        return input.to_owned();
    }
    // The Markdown parser owns the rules for fence lengths, indentation and
    // inline code delimiters. Its byte offsets refer to the original source.
    let protected = code_ranges(input);
    // Build the regex dynamically to include custom directive names
    let mut type_names: Vec<&str> = vec![
        "tip", "warning", "caution", "danger", "info", "note", "details", "tabs", "steps",
    ];
    for d in custom_directives {
        type_names.push(d.name());
    }
    let types_pattern = type_names
        .into_iter()
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join("|");

    let open_re = Regex::new(&format!(r"^:::\s*({})(.*)$", types_pattern)).expect("valid regex");
    let close_re = &*CLOSE_RE;
    let tab_header_re = &*TAB_HEADER_RE;

    let mut output = String::with_capacity(input.len());
    let mut in_container = false;
    let mut container_type: Option<ContainerType> = None;
    let mut is_details = false;

    // Custom directive state
    let mut active_custom_directive: Option<&dyn ContainerDirective> = None;
    let mut custom_title = String::new();
    let mut custom_body = String::new();

    // Tabs state
    let mut in_tab_panel = false;
    let mut tab_headers: Vec<String> = Vec::new();
    let mut tab_panels: Vec<String> = Vec::new();
    let mut current_panel = String::new();
    // Monotonic counter used to give each tabs container in the document a
    // unique group id, so generated `id="tab-<g>-<i>"` / `aria-controls`
    // references stay within scope (T-UI-7).
    let mut tabs_group_counter: usize = 0;
    let mut current_tabs_group: usize = 0;

    let mut offset = 0;
    let mut ranges = protected.iter().peekable();
    for raw in input.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\r', '\n']);
        while ranges.peek().is_some_and(|range| range.end <= offset) {
            ranges.next();
        }
        let literal = ranges.peek().is_some_and(|range| range.contains(&offset));
        offset += raw.len();
        if !in_container && !literal {
            if let Some(caps) = open_re.captures(line) {
                let type_str = caps.get(1).unwrap().as_str();
                let title_part = caps.get(2).map(|m| m.as_str().trim()).unwrap_or("");

                // Try built-in first
                if let Some(ct) = ContainerType::from_str(type_str) {
                    is_details = ct == ContainerType::Details;

                    match ct {
                        ContainerType::Tabs => {
                            in_tab_panel = false;
                            tab_headers.clear();
                            tab_panels.clear();
                            current_panel.clear();
                            current_tabs_group = tabs_group_counter;
                            tabs_group_counter += 1;
                            container_type = Some(ct);
                            in_container = true;
                        }
                        ContainerType::Steps => {
                            output.push_str("<div class=\"steps-container\">\n\n");
                            container_type = Some(ct);
                            in_container = true;
                        }
                        ContainerType::Details => {
                            let title = if title_part.is_empty() {
                                ct.default_title().to_string()
                            } else {
                                title_part.to_string()
                            };
                            output.push_str(&format!(
                                "<details class=\"container {}\">\n<summary>{}</summary>\n\n",
                                ct.css_class(),
                                html_escape(&title)
                            ));
                            container_type = Some(ct);
                            in_container = true;
                        }
                        _ => {
                            let title = if title_part.is_empty() {
                                ct.default_title().to_string()
                            } else {
                                title_part.to_string()
                            };
                            output.push_str(&format!(
                                "<div class=\"container {}\">\n<div class=\"container-title\">{}</div>\n\n",
                                ct.css_class(),
                                html_escape(&title)
                            ));
                            container_type = Some(ct);
                            in_container = true;
                        }
                    }
                } else {
                    // Try custom directives
                    let directive = custom_directives
                        .iter()
                        .find(|d| d.name().eq_ignore_ascii_case(type_str));
                    if let Some(d) = directive {
                        active_custom_directive = Some(d.as_ref());
                        custom_title = title_part.to_string();
                        custom_body.clear();
                        in_container = true;
                    }
                }
                continue;
            }
        } else if !literal && close_re.is_match(line) {
            // Closing a custom directive?
            if let Some(directive) = active_custom_directive.take() {
                let rendered = directive.render(&custom_title, &custom_body);
                output.push_str(&rendered);
                output.push('\n');
                custom_title.clear();
                custom_body.clear();
                in_container = false;
                continue;
            }

            match &container_type {
                Some(ContainerType::Tabs) => {
                    // Close last tab panel
                    if in_tab_panel {
                        tab_panels.push(current_panel.clone());
                        current_panel.clear();
                    }
                    render_tabs_html(&mut output, current_tabs_group, &tab_headers, &tab_panels);
                    tab_headers.clear();
                    tab_panels.clear();
                    in_tab_panel = false;
                }
                Some(ContainerType::Steps) => {
                    output.push_str("\n</div>\n");
                }
                _ => {
                    if is_details {
                        output.push_str("\n</details>\n");
                    } else {
                        output.push_str("\n</div>\n");
                    }
                }
            }
            in_container = false;
            container_type = None;
            is_details = false;
            continue;
        }

        // Accumulating body for a custom directive
        if active_custom_directive.is_some() {
            custom_body.push_str(line);
            custom_body.push('\n');
            continue;
        }

        // Handle tab content
        if matches!(&container_type, Some(ContainerType::Tabs)) {
            if !literal && let Some(caps) = tab_header_re.captures(line) {
                let title = caps.get(1).unwrap().as_str().trim().to_string();
                if in_tab_panel {
                    tab_panels.push(current_panel.clone());
                    current_panel.clear();
                }
                tab_headers.push(title);
                in_tab_panel = true;
                continue;
            }
            if in_tab_panel {
                current_panel.push_str(line);
                current_panel.push('\n');
                continue;
            }
            continue;
        }

        output.push_str(line);
        output.push('\n');
    }

    // If container was never closed, close it
    if in_container {
        // Identify the directive type for the warning
        let ct_name: String = if let Some(d) = active_custom_directive.as_ref() {
            d.name().to_string()
        } else if let Some(ct) = &container_type {
            ct.css_class().to_string()
        } else {
            "container".to_string()
        };
        tracing::warn!(
            "Unclosed `:::{}` directive reached end of input — auto-closed. \
             Add a `:::` line to silence this warning.",
            ct_name
        );

        if let Some(directive) = active_custom_directive.take() {
            let rendered = directive.render(&custom_title, &custom_body);
            output.push_str(&rendered);
            output.push('\n');
        } else {
            match &container_type {
                Some(ContainerType::Tabs) => {
                    if in_tab_panel {
                        tab_panels.push(current_panel.clone());
                    }
                    render_tabs_html(&mut output, current_tabs_group, &tab_headers, &tab_panels);
                }
                Some(ContainerType::Steps) => {
                    output.push_str("\n</div>\n");
                }
                _ => {
                    if is_details {
                        output.push_str("\n</details>\n");
                    } else {
                        output.push_str("\n</div>\n");
                    }
                }
            }
        }
    }

    if !output.contains("{badge:") {
        return output;
    }
    // Container expansion changes offsets, so index the expanded text here.
    let ranges = code_ranges(&output);
    let mut ranges = ranges.iter().peekable();
    let result = BADGE_RE.replace_all(&output, |caps: &regex::Captures| {
        let matched = caps.get(0).unwrap();
        while ranges
            .peek()
            .is_some_and(|range| range.end <= matched.start())
        {
            ranges.next();
        }
        if ranges
            .peek()
            .is_some_and(|range| range.start < matched.end())
        {
            return matched.as_str().to_owned();
        }
        // Safe: the regex has exactly 2 capture groups.
        let badge_type = caps.get(1).expect("regex has 2 groups").as_str();
        let badge_text = caps.get(2).expect("regex has 2 groups").as_str();
        format!(
            "<span class=\"badge badge-{}\">{}</span>",
            badge_type,
            html_escape(badge_text)
        )
    });

    result.into_owned()
}

fn code_ranges(input: &str) -> Vec<std::ops::Range<usize>> {
    Parser::new(input)
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(event, Event::Start(Tag::CodeBlock(_)) | Event::Code(_)).then_some(range)
        })
        .collect()
}

/// Render a tabs container to HTML with full WAI-ARIA markup.
///
/// Each tabs container gets a unique `group` id so `aria-controls` /
/// `aria-labelledby` references stay unambiguous within a page. The first
/// tab is pre-selected; every other tab is `hidden` and `tabindex="-1"`,
/// matching the [Tabs Pattern](https://www.w3.org/WAI/ARIA/apg/patterns/tabs/).
fn render_tabs_html(out: &mut String, group: usize, headers: &[String], panels: &[String]) {
    out.push_str("<div class=\"tabs-container\">\n<div class=\"tabs-header\" role=\"tablist\">\n");
    for (i, header) in headers.iter().enumerate() {
        let is_active = i == 0;
        let active_cls = if is_active { " active" } else { "" };
        let selected = if is_active { "true" } else { "false" };
        let tabindex = if is_active { "0" } else { "-1" };
        out.push_str(&format!(
            "<button class=\"tab-btn{active_cls}\" role=\"tab\" \
             id=\"tab-{group}-{i}\" data-tab=\"{i}\" \
             aria-selected=\"{selected}\" aria-controls=\"panel-{group}-{i}\" \
             tabindex=\"{tabindex}\">{header}</button>\n",
            header = html_escape(header)
        ));
    }
    out.push_str("</div>\n");
    for (i, panel) in panels.iter().enumerate() {
        let is_active = i == 0;
        let active_cls = if is_active { " active" } else { "" };
        let hidden_attr = if is_active { "" } else { " hidden" };
        out.push_str(&format!(
            "<div class=\"tab-panel{active_cls}\" role=\"tabpanel\" \
             id=\"panel-{group}-{i}\" data-tab=\"{i}\" \
             aria-labelledby=\"tab-{group}-{i}\"{hidden_attr}>\n\n{body}\n</div>\n",
            body = panel.trim()
        ));
    }
    out.push_str("</div>\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_container_tip() {
        let input = "::: tip\nSome advice\n:::\n";
        let output = preprocess_containers(input, &[]);
        assert!(output.contains(r#"class="container tip""#));
        assert!(output.contains("TIP"));
        assert!(output.contains("Some advice"));
    }

    #[test]
    fn test_container_custom_title() {
        let input = "::: warning Be careful!\nDon't do this.\n:::\n";
        let output = preprocess_containers(input, &[]);
        assert!(output.contains("Be careful!"));
    }

    #[test]
    fn test_container_details() {
        let input = "::: details Click to expand\nHidden content\n:::\n";
        let output = preprocess_containers(input, &[]);
        assert!(output.contains("<details"));
        assert!(output.contains("<summary>Click to expand</summary>"));
    }

    #[test]
    fn test_tabs() {
        let input =
            "::: tabs\n== npm\n```bash\nnpm install\n```\n== yarn\n```bash\nyarn add\n```\n:::\n";
        let output = preprocess_containers(input, &[]);
        assert!(output.contains("tabs-container"));
        assert!(output.contains("tab-btn"));
        assert!(output.contains("npm"));
        assert!(output.contains("yarn"));
        // WAI-ARIA tabs pattern — T-UI-7
        assert!(output.contains(r#"role="tablist""#));
        assert!(output.contains(r#"role="tab""#));
        assert!(output.contains(r#"role="tabpanel""#));
        assert!(output.contains(r#"aria-selected="true""#));
        assert!(output.contains(r#"aria-selected="false""#));
        assert!(output.contains(r#"aria-controls="panel-0-0""#));
        assert!(output.contains(r#"aria-labelledby="tab-0-0""#));
        // Non-active panel should be hidden
        assert!(output.contains(" hidden>"));
    }

    #[test]
    fn test_tabs_group_ids_are_unique() {
        // Two separate tabs containers in the same document must get
        // distinct group numbers so ARIA references don't collide.
        let input = "::: tabs\n== A\ntext\n:::\n\n::: tabs\n== B\ntext\n:::\n";
        let output = preprocess_containers(input, &[]);
        assert!(output.contains(r#"id="tab-0-0""#));
        assert!(output.contains(r#"id="tab-1-0""#));
    }

    #[test]
    fn test_steps() {
        let input = "::: steps\n### Step 1\nDo this\n### Step 2\nDo that\n:::\n";
        let output = preprocess_containers(input, &[]);
        assert!(output.contains("steps-container"));
    }

    #[test]
    fn test_badge_inline() {
        let input = "This is {badge:tip|New} feature\n";
        let output = preprocess_containers(input, &[]);
        assert!(output.contains(r#"<span class="badge badge-tip">New</span>"#));
    }

    #[test]
    fn directives_inside_markdown_examples_remain_literal() {
        let input = "~~~md\n::: tip\n{badge:info|x}\n:::\n~~~\n\n    {badge:tip|example}\n\n`{badge:tip|inline}`\n\n{badge:tip|real}\n";
        let output = preprocess_containers(input, &[]);
        assert!(output.starts_with(input.split("{badge:tip|real}").next().unwrap()));
        assert!(output.contains(r#"<span class="badge badge-tip">real</span>"#));
        let tabs = preprocess_containers(
            "::: tabs\n== One\n```\n== Fake\n:::\n```\n== Two\n:::\n",
            &[],
        );
        assert_eq!(tabs.matches("role=\"tab\"").count(), 2);
        assert!(tabs.contains("== Fake\n:::\n"));
    }

    #[test]
    fn container_titles_and_badges_are_escaped() {
        let input = "::: warning <script>alert(1)</script>\nBody\n:::\n{badge:tip|<img src=x onerror=alert(1)>}\n";
        let output = preprocess_containers(input, &[]);
        assert!(output.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(output.contains("&lt;img src=x onerror=alert(1)&gt;"));
        assert!(!output.contains("<script>alert(1)</script>"));
        assert!(!output.contains("<img src=x onerror=alert(1)>"));
    }

    #[test]
    fn test_custom_directive() {
        struct TestDirective;
        impl ContainerDirective for TestDirective {
            fn name(&self) -> &str {
                "mybox"
            }
            fn render(&self, title: &str, body: &str) -> String {
                format!(
                    "<div class=\"mybox\"><h3>{}</h3>{}</div>",
                    title,
                    body.trim()
                )
            }
        }

        let directives: Vec<Box<dyn ContainerDirective>> = vec![Box::new(TestDirective)];
        let input = "::: mybox Hello\nSome content\n:::\n";
        let output = preprocess_containers(input, &directives);
        assert!(output.contains(r#"class="mybox""#));
        assert!(output.contains("Hello"));
        assert!(output.contains("Some content"));
    }
}
