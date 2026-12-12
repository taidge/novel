//! Generic paginator for collection / taxonomy list pages.

use serde::Serialize;

use crate::config::PaginationConfig;

#[derive(Debug, Clone, Serialize)]
pub struct PageRef {
    pub title: String,
    pub url: String,
    pub published_at: Option<String>,
    pub summary_html: Option<String>,
}

/// One paginated page.
#[derive(Debug, Clone, Serialize)]
pub struct Paginator {
    pub current: usize,
    pub total_pages: usize,
    pub total_items: usize,
    pub items: Vec<PageRef>,
    pub prev_url: Option<String>,
    pub next_url: Option<String>,
    /// Route path for THIS paginator instance
    pub route_path: String,
    /// Base route (collection/term root, e.g. "/posts/")
    pub base_route: String,
}

/// Materialize each page reference once, directly into its destination page.
/// Empty collections still generate their first list page.
pub(crate) fn paginate(
    base_route: &str,
    mut items: impl ExactSizeIterator<Item = PageRef>,
    per_page: Option<usize>,
    config: &PaginationConfig,
) -> Vec<Paginator> {
    let total_items = items.len();
    let per = per_page.unwrap_or(total_items).max(1);
    let total_pages = total_items.div_ceil(per).max(1);

    let mut out = Vec::with_capacity(total_pages);
    for n in 1..=total_pages {
        out.push(Paginator {
            current: n,
            total_pages,
            total_items,
            items: items.by_ref().take(per).collect(),
            prev_url: (n > 1).then(|| page_url(base_route, n - 1, config)),
            next_url: (n < total_pages).then(|| page_url(base_route, n + 1, config)),
            route_path: page_url(base_route, n, config),
            base_route: base_route.to_owned(),
        });
    }
    out
}

pub(crate) fn first_page_url(base: &str, config: &PaginationConfig) -> String {
    page_url(base, 1, config)
}

fn page_url(base: &str, n: usize, config: &PaginationConfig) -> String {
    if n == 1 && config.first_page_in_root {
        return base.to_string();
    }
    format!("{}/{}/{n}/", base.trim_end_matches('/'), config.page_path)
}
