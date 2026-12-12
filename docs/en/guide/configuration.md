---
title: Configuration
description: Configure Novel with novel.toml and understand the options that control site behavior.
---

# Configuration

Novel rejects unknown keys in site settings, collection settings and page front matter. Put plugin options in `[plugins.<name>]` and custom page fields under `extra` in front matter. Each `sass.entries` item must contain exactly two non-empty paths, input and output. Configured Sass and image processing require the corresponding Cargo features and a filesystem project.

Novel is configured via a `novel.toml` file in your project root. All fields are optional and have sensible defaults.

## Basic Options

```toml title="novel.toml"
# Site title displayed in the navbar and page titles
title = "My Docs"

# Site description used in meta tags
description = "Documentation for my project"

# Documentation root directory (relative to project root)
docs_dir = "docs"

# Output directory for the built site
output_dir = "dist"

# Base URL path — set this when deploying to a subpath
# e.g. "/docs/" for https://example.com/docs/
base = "/"

# Default language (used in <html lang="...">)
lang = "en"

# Full site URL — enables sitemap.xml and feed.xml generation
site_url = "https://example.com"

# Path to logo image (displayed in the navbar)
logo = "/logo.svg"

# Path to favicon
icon = "/favicon.ico"

```

## Markdown Options

```toml title="novel.toml"
[markdown]
# Show line numbers on all code blocks by default
show_line_numbers = false

# Wrap long code lines by default
default_wrap_code = false

# Check for dead internal links during build
check_dead_links = false
```

## Theme Options

```toml title="novel.toml"
[theme]
# Enable the dark/light mode toggle
dark_mode = true

# Footer text (HTML is supported)
footer = "Built with Novel | Apache 2.0 License"

# Show Git updated timestamps on pages
show_git_updated_at = true

# Custom text for the Git updated timestamp label
git_updated_text = "Last updated"

# "Edit this page" URL prefix
# The page's relative file path is appended to this URL
edit_url = "https://github.com/user/repo/edit/main/docs/"

# Custom text for the edit action
edit_text = "Edit this page"

# Source code repository URL (shows GitHub icon in navbar)
source_url = "https://github.com/user/repo"
```

### Navigation

By default, navigation is auto-generated from top-level directories in your docs folder. To customise:

```toml title="novel.toml"
[[theme.nav]]
text = "Guide"
url = "/guide/"

[[theme.nav]]
text = "API"
url = "/api/"

[[theme.nav]]
text = "Blog"
url = "https://blog.example.com"
```

### Sidebar

By default, sidebar is auto-generated from the directory structure and `_meta.json` files. To customise:

```toml title="novel.toml"
# Sidebar for pages under /guide/
[[theme.sidebar."/guide/"]]
type = "link"
text = "Getting Started"
url = "/guide/getting-started"

[[theme.sidebar."/guide/"]]
type = "link"
text = "Configuration"
url = "/guide/configuration"
```

### Social Links

```toml title="novel.toml"
[[theme.social_links]]
icon = "GitHub"
url = "https://github.com/user/repo"

[[theme.social_links]]
icon = "Twitter"
url = "https://twitter.com/user"
```

### Banner

Display an announcement banner at the top of every page:

```toml title="novel.toml"
[theme.banner]
text = "Novel v1.0 is released!"
url = "/guide/getting-started"
dismissible = true
```

## General SSG Options

Novel can build blogs and content sites in addition to documentation. The following sections are all optional and default to off. See [General SSG Mode](./general-ssg) for the full reference.

```toml
[content]
drafts = false                 # include draft: true pages
future = false                 # include pages with published_at > today
summary_separator = "<!-- more -->"

[pagination]
page_path = "page"             # /posts/page/2/
first_page_in_root = true      # first page lives at /posts/

[taxonomies.tags]

[taxonomies.categories]

# Theme pack: extra template loader path
[theme]
pack = "./themes/midnight"

# SCSS (requires `sass` cargo feature)
[sass]
entries    = [["assets/scss/main.scss", "assets/css/main.css"]]
load_paths = ["assets/scss"]

# Image resize (requires `images` cargo feature)
[images]
sizes   = [400, 800, 1600]
```

## Versioning

```toml
[versions]
current = "next"

[[versions.items]]
code = "next"
label = "Next"
dir = "next"

[[versions.items]]
code = "v1"
label = "1.0"
dir = "v1"
```

See [Versioning](./versioning) for routing and selector behavior.

## AI and Markdown Mirrors

```toml
[markdown_mirror]
enabled = true
strip_frontmatter = true
```

`LlmsTxtPlugin` and `MarkdownMirrorPlugin` are enabled by the CLI. See [AI Context Files](./llms).

## Offline / PWA

```toml
[pwa]
enabled = false
name = "My Docs"
short_name = "Docs"
theme_color = "#3b82f6"
background_color = "#ffffff"
display = "standalone"
cache_search_index = true
```

See [Offline / PWA](./offline).

## Page Feedback

```toml
[feedback]
enabled = false
question = "Was this page helpful?"
positive_text = "Yes"
negative_text = "No"
thanks_text = "Thanks for the feedback."
positive_url = "https://github.com/user/repo/discussions"
negative_url = "https://github.com/user/repo/issues/new"
```

See [Page Feedback](./feedback).

## Custom Templates

Novel checks a `templates/` folder in your project root before falling back to the built-in embedded templates. Override only the files you need; any missing template still uses the default version.

```text
templates/
  base.html
  doc.html
  home.html
  404.html
```

## Full Example

```toml title="novel.toml"
title = "My Project"
description = "Documentation for My Project"
docs_dir = "docs"
output_dir = "dist"
base = "/"
lang = "en"
site_url = "https://my-project.dev"
logo = "/logo.svg"
icon = "/favicon.ico"

[markdown]
show_line_numbers = false
check_dead_links = true

[theme]
dark_mode = true
footer = "Copyright 2025 My Project"
show_git_updated_at = true
edit_url = "https://github.com/user/my-project/edit/main/docs/"
source_url = "https://github.com/user/my-project"

[[theme.nav]]
text = "Guide"
url = "/guide/"

[[theme.nav]]
text = "API"
url = "/api/"

[theme.banner]
text = "v1.0 is out!"
url = "/guide/getting-started"
dismissible = true
```
