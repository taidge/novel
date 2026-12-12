---
title: Search
description: Configure Novel's built-in client-side search index and search UI.
---

# Search

Novel includes built-in client-side search with no external dependencies or services required.

## How It Works

During `novel build`, a search index (`search-index.json`) is generated from all pages. The search is fully client-side — no server or third-party service needed.

The search index includes:
- Page titles
- Introductory text in `content`, or the full text if the page has no indexed headings
- Each anchored section's heading, anchor and text in `sections`
- Page descriptions

## Using Search

The search box is displayed in the sidebar on every documentation page. You can also press `/` on your keyboard to focus the search input from anywhere on the page.

### Keyboard Shortcuts

| Key | Action |
|-----|--------|
| `/` | Focus the search input |
| `Escape` | Close search results |
| `Arrow Up/Down` | Navigate between results |
| `Enter` | Go to the selected result |

## Search Ranking

Results are ranked by relevance:

1. Exact matches in page titles add 20 points.
2. Section headings add 8 points for an exact match.
3. Matches in the introduction and section bodies add 2 points each.

Fuzzy matches contribute smaller scores. Search shows up to ten pages with up to two matching section links per page.

## Search Preview

Each search result shows:
- The page title (with the matched term highlighted)
- A content preview showing the surrounding context of the match

## Performance

The search index is loaded lazily — it's only fetched when the search input is first focused. This means the search index does not impact initial page load performance.
