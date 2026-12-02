use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use crate::model::page::PageData;

type Dates = Arc<HashMap<PathBuf, String>>;

struct History {
    root: PathBuf,
    head: String,
    dates: Dates,
}

// A dev server typically rebuilds one project. Bound the cache to the last checkout.
static HISTORY: Mutex<Option<History>> = Mutex::new(None);

pub(crate) struct GitDates {
    source: PathBuf,
    dates: Option<Dates>,
}

impl GitDates {
    pub(crate) fn load(source: &Path, enabled: bool) -> Self {
        Self {
            source: source.to_path_buf(),
            dates: enabled.then(|| history(source)).flatten(),
        }
    }

    pub(crate) fn apply(&self, scope: &Path, pages: &mut [PageData]) {
        let (Some(dates), Ok(prefix)) = (&self.dates, scope.strip_prefix(&self.source)) else {
            return;
        };
        for page in pages {
            page.git_updated_at = dates.get(&prefix.join(&page.route.relative_path)).cloned();
        }
    }
}

fn history(source: &Path) -> Option<Dates> {
    let root = source.canonicalize().ok()?;
    let head = Command::new("git")
        .current_dir(&root)
        .args(["rev-parse", "--verify", "HEAD"])
        .output()
        .ok()?;
    if !head.status.success() {
        return None;
    }
    let head = String::from_utf8(head.stdout).ok()?.trim().to_owned();
    {
        let cache = HISTORY.lock().ok()?;
        if let Some(cached) = &*cache
            && cached.root == root
            && cached.head == head
        {
            return Some(Arc::clone(&cached.dates));
        }
    }
    let log = Command::new("git")
        .current_dir(&root)
        .args([
            "log",
            "--relative",
            "--date=short",
            "--format=%x00%ad",
            "--name-only",
            "-z",
            "--no-renames",
            &head,
            "--",
            "*.md",
            "*.typ",
        ])
        .output()
        .ok()?;
    if !log.status.success() {
        return None;
    }
    let dates = Arc::new(parse_dates(&log.stdout));
    *HISTORY.lock().ok()? = Some(History {
        root,
        head,
        dates: Arc::clone(&dates),
    });
    Some(dates)
}

// A NUL before each date distinguishes commit records from arbitrary path names.
// Git adds one newline before the first path of each commit.
fn parse_dates(log: &[u8]) -> HashMap<PathBuf, String> {
    let mut paths = HashMap::new();
    let mut fields = log.split(|&b| b == 0);
    let mut date = "";
    let mut first_path = false;
    while let Some(field) = fields.next() {
        if field.is_empty() {
            let Some(value) = fields.next() else { break };
            date = std::str::from_utf8(value).unwrap_or_default();
            first_path = true;
            continue;
        }
        let name = if first_path {
            field.strip_prefix(b"\n").unwrap_or(field)
        } else {
            field
        };
        first_path = false;
        if let Ok(name) = std::str::from_utf8(name) {
            paths
                .entry(PathBuf::from(name))
                .or_insert_with(|| date.to_owned());
        }
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_date_wins_and_git_filename_delimiters_are_preserved() {
        let log = b"\x002026-06-01\x00\ndir/new.md\x00\nline.md\x00\x002025-01-01\x00\ndir/old.md\x00dir/new.md\x00";
        let dates = parse_dates(log);
        assert_eq!(dates[Path::new("dir/new.md")], "2026-06-01");
        assert_eq!(dates[Path::new("\nline.md")], "2026-06-01");
        assert_eq!(dates[Path::new("dir/old.md")], "2025-01-01");
    }
}
