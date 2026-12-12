//! Derive collection, series, archive and taxonomy pages from published content.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

use slug::slugify;

use crate::config::SiteConfig;
use crate::content::{self, Collection};
use crate::model::content::CollectionConfig;
use crate::model::page::PageData;
use crate::pagination::{self, PageRef, Paginator};
use crate::template::TermSummary;
use crate::{taxonomy, util};

/// A virtual list page (collection / term / series / archive, paginated).
pub(crate) struct ListPage {
    pub route_path: String,
    pub title: String,
    pub template_name: String,
    pub paginator: Paginator,
}

/// A taxonomy overview (terms cloud) page (e.g. `/tags/`).
pub(crate) struct TermsPage {
    pub route_path: String,
    pub title: String,
    pub terms: Vec<TermSummary>,
}

enum ListKind<'a> {
    Collection(&'a CollectionConfig),
    Series,
    Archive,
    Term(Option<usize>),
}

fn append_list(
    out: &mut Vec<ListPage>,
    config: &crate::config::PaginationConfig,
    base: &str,
    title: String,
    mut entries: Vec<&PageData>,
    kind: ListKind<'_>,
) {
    let published = |page: &&PageData| {
        page.published_at
            .as_deref()
            .and_then(crate::dates::timestamp)
    };
    match kind {
        ListKind::Collection(collection) => {
            content::sort_collection_entries(&mut entries, collection)
        }
        ListKind::Series => entries.sort_by_key(published),
        ListKind::Term(_) | ListKind::Archive => {
            entries.sort_by_key(|page| Reverse(published(page)))
        }
    }
    let (per_page, template) = match kind {
        ListKind::Collection(collection) => (
            collection.per_page,
            list_template_name(&collection.list_layout),
        ),
        ListKind::Term(size) => (size, "list.html".into()),
        ListKind::Series | ListKind::Archive => (None, "list.html".into()),
    };
    // Collection lists alone fall back to the escaped description.
    let fallback = matches!(kind, ListKind::Collection(_));
    let items = entries.into_iter().map(|page| PageRef {
        title: page.title.clone(),
        url: page.route.route_path.clone(),
        published_at: page.published_at.clone(),
        summary_html: page.summary_html.clone().or_else(|| {
            (fallback && !page.description.is_empty())
                .then(|| format!("<p>{}</p>", util::html_escape(&page.description)))
        }),
    });
    for paginator in pagination::paginate(base, items, per_page, config) {
        out.push(ListPage {
            route_path: paginator.route_path.clone(),
            title: title.clone(),
            template_name: template.clone(),
            paginator,
        });
    }
}

pub(crate) fn generated_pages(
    config: &SiteConfig,
    pages: &[PageData],
    collections: &HashMap<String, Collection>,
) -> (Vec<ListPage>, Vec<TermsPage>) {
    let mut list_pages = Vec::new();
    let mut series = BTreeMap::<&str, Vec<&PageData>>::new();
    let mut archives = BTreeMap::<&str, Vec<&PageData>>::new();
    let mut members = HashMap::<&str, Vec<&PageData>>::new();
    for page in pages {
        if let Some(name) = page.collection.as_deref()
            && page.route.route_path.trim_matches('/') != name
        {
            members.entry(name).or_default().push(page);
        }
        if let Some(name) = page.frontmatter.series.as_deref() {
            series.entry(name).or_default().push(page);
        }
        if let Some(date) = page.published_at.as_deref() {
            for period in [date.get(..4), date.get(..7)].into_iter().flatten() {
                archives.entry(period).or_default().push(page);
            }
        }
    }

    for (name, collection) in collections {
        if collection.config.publish {
            append_list(
                &mut list_pages,
                &config.pagination,
                &format!("/{name}/"),
                capitalize(name),
                members.remove(name.as_str()).unwrap_or_default(),
                ListKind::Collection(&collection.config),
            );
        }
    }
    for (name, entries) in series {
        append_list(
            &mut list_pages,
            &config.pagination,
            &format!("/series/{}/", slugify(name)),
            format!("Series: {name}"),
            entries,
            ListKind::Series,
        );
    }
    for (period, entries) in archives {
        append_list(
            &mut list_pages,
            &config.pagination,
            &format!("/archive/{}/", period.replace('-', "/")),
            format!("Archive: {period}"),
            entries,
            ListKind::Archive,
        );
    }

    let mut terms_pages = Vec::new();
    let tax_set = taxonomy::build(pages, &config.taxonomies);
    for (key, tax_cfg) in &config.taxonomies {
        let Some(idx) = tax_set.by_key.get(key) else {
            continue;
        };

        for (term, indices) in &idx.terms {
            append_list(
                &mut list_pages,
                &config.pagination,
                &taxonomy::term_route(key, term, tax_cfg),
                format!("{key}: {term}"),
                indices.iter().map(|i| &pages[*i]).collect(),
                ListKind::Term(tax_cfg.per_page),
            );
        }

        // Taxonomy overview page (terms cloud)
        let mut summaries: Vec<TermSummary> = idx
            .terms
            .iter()
            .map(|(term, ids)| TermSummary {
                name: term.clone(),
                slug: slugify(term),
                url: pagination::first_page_url(
                    &taxonomy::term_route(key, term, tax_cfg),
                    &config.pagination,
                ),
                count: ids.len(),
            })
            .collect();
        summaries.sort_by_key(|summary| Reverse(summary.count));
        terms_pages.push(TermsPage {
            route_path: taxonomy::taxonomy_route(key),
            title: capitalize(key),
            terms: summaries,
        });
    }

    list_pages.sort_by(|a, b| a.route_path.cmp(&b.route_path));
    terms_pages.sort_by(|a, b| a.route_path.cmp(&b.route_path));
    (list_pages, terms_pages)
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn list_template_name(layout: &str) -> String {
    let trimmed = layout.trim();
    if trimmed.is_empty() {
        "list.html".to_string()
    } else if trimmed.ends_with(".html") {
        trimmed.to_string()
    } else {
        format!("{trimmed}.html")
    }
}
