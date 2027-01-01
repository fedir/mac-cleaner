use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chrono::Local;
use humansize::{format_size, BINARY};

use crate::model::Batch;

/// Where cleanup reports go, relative to the home directory.
pub const REPORT_DIR: &str = "Library/Logs/mac-cleaner";

pub struct TrashedItem {
    pub path: PathBuf,
    pub size: u64,
    pub category: String,
    /// For duplicate removals: the full path of the clone that was kept instead.
    pub kept_counterpart: Option<PathBuf>,
}

pub struct CleanResult {
    pub trashed: Vec<TrashedItem>,
    pub failed: Vec<(PathBuf, String)>,
    pub bytes_trashed: u64,
}

/// Moves every item belonging to a selected batch to the Trash (never permanently deletes).
/// In dry-run mode, nothing is touched — the result reports what *would* have been trashed.
///
/// A duplicate group promises that its `keep` copy survives, so anything that would break that
/// promise is refused and reported as a failure: selected items that are (or contain) a kept copy,
/// and duplicates whose kept copy has disappeared since the scan.
///
/// `proceed` is called before each item; returning `false` stops the run there, leaving the
/// remaining items untouched.
pub fn clean(batches: &[Batch], dry_run: bool, mut proceed: impl FnMut() -> bool) -> CleanResult {
    let mut result = CleanResult {
        trashed: Vec::new(),
        failed: Vec::new(),
        bytes_trashed: 0,
    };

    let kept: HashSet<&Path> = batches
        .iter()
        .filter(|b| b.selected)
        .filter_map(|b| b.keep.as_deref())
        .collect();

    for batch in batches.iter().filter(|b| b.selected && b.is_deletable()) {
        let category = batch.category.title();
        let keep_missing = batch.keep.as_ref().is_some_and(|k| !k.is_file());
        for item in &batch.items {
            if !proceed() {
                return result;
            }
            let refusal = if keep_missing {
                Some("skipped: the copy to keep no longer exists")
            } else if kept.iter().any(|k| k.starts_with(&item.path)) {
                Some("skipped: this is the copy kept for a selected duplicate group")
            } else {
                None
            };
            if let Some(reason) = refusal {
                result.failed.push((item.path.clone(), reason.to_string()));
                continue;
            }
            let trashed_item = || TrashedItem {
                path: item.path.clone(),
                size: item.size,
                category: category.clone(),
                kept_counterpart: batch.keep.clone(),
            };
            if dry_run {
                result.trashed.push(trashed_item());
                result.bytes_trashed += item.size;
                continue;
            }
            match trash::delete(&item.path) {
                Ok(()) => {
                    result.trashed.push(trashed_item());
                    result.bytes_trashed += item.size;
                }
                Err(e) => result.failed.push((item.path.clone(), e.to_string())),
            }
        }
    }

    result
}

/// Writes a timestamped, human-readable report of a clean operation to
/// `~/Library/Logs/mac-cleaner/`, one file per run, listing exactly which file was removed from
/// which folder. Returns the path it wrote to.
pub fn write_report(home: &Path, result: &CleanResult, dry_run: bool) -> io::Result<PathBuf> {
    let dir = home.join(REPORT_DIR);
    fs::create_dir_all(&dir)?;

    let now = Local::now();
    let path = dir.join(format!("cleanup-{}.log", now.format("%Y%m%d-%H%M%S")));

    let mut out = String::new();
    out.push_str(&format!(
        "mac-cleaner cleanup report — {}\n",
        now.format("%Y-%m-%d %H:%M:%S")
    ));
    out.push_str(if dry_run {
        "Mode: DRY RUN — nothing was actually moved to the Trash\n"
    } else {
        "Mode: files moved to the Trash (recoverable from Finder until emptied)\n"
    });
    out.push_str(&format!(
        "Total: {} across {} item(s); disk space is freed once the Trash is emptied\n\n",
        format_size(result.bytes_trashed, BINARY),
        result.trashed.len()
    ));

    let mut current_category: Option<&str> = None;
    for item in &result.trashed {
        if current_category != Some(item.category.as_str()) {
            out.push_str(&format!("[{}]\n", item.category));
            current_category = Some(item.category.as_str());
        }
        let folder = item
            .path
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let name = item
            .path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        out.push_str(&format!(
            "  {:>10}  {}  (in {folder})\n",
            format_size(item.size, BINARY),
            name
        ));
        if let Some(kept) = &item.kept_counterpart {
            out.push_str(&format!("      kept copy at: {}\n", kept.display()));
        }
    }

    if !result.failed.is_empty() {
        out.push_str(&format!("\nFailed ({}):\n", result.failed.len()));
        for (path, err) in &result.failed {
            out.push_str(&format!("  {} — {err}\n", path.display()));
        }
    }

    fs::write(&path, out)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Candidate, Category};

    fn batch(category: Category, path: &Path, keep: Option<&Path>) -> Batch {
        Batch {
            category,
            label: "test".into(),
            items: vec![Candidate {
                path: path.to_path_buf(),
                size: 10,
                is_dir: false,
                last_accessed: None,
            }],
            keep: keep.map(Path::to_path_buf),
            selected: true,
            note: None,
            irreplaceable: false,
        }
    }

    // Dry runs share the selection logic with real runs, so these never touch the Trash.

    #[test]
    fn kept_copy_is_never_trashed_through_another_batch() {
        // Any file that exists will do as the kept copy.
        let keep = std::env::current_exe().unwrap();
        let dupe = Path::new("/nonexistent/dupe");
        for covering in [keep.as_path(), keep.parent().unwrap()] {
            let batches = [
                batch(Category::LargeOld, covering, None),
                batch(Category::Duplicates, dupe, Some(&keep)),
            ];
            let result = clean(&batches, true, || true);
            assert_eq!(result.trashed.len(), 1);
            assert_eq!(result.trashed[0].path, dupe);
            assert_eq!(result.failed.len(), 1);
            assert_eq!(result.failed[0].0, covering);
        }
    }

    #[test]
    fn kept_copy_can_be_trashed_when_its_duplicates_are_not_selected() {
        let keep = std::env::current_exe().unwrap();
        let mut dupes = batch(Category::Duplicates, Path::new("/nonexistent"), Some(&keep));
        dupes.selected = false;
        let result = clean(
            &[batch(Category::LargeOld, &keep, None), dupes],
            true,
            || true,
        );
        assert_eq!(result.trashed.len(), 1);
        assert!(result.failed.is_empty());
    }

    #[test]
    fn duplicates_are_refused_when_kept_copy_is_gone() {
        let batches = [batch(
            Category::Duplicates,
            Path::new("/nonexistent/dupe"),
            Some(Path::new("/nonexistent/keep")),
        )];
        let result = clean(&batches, true, || true);
        assert!(result.trashed.is_empty());
        assert_eq!(result.failed.len(), 1);
    }

    #[test]
    fn stops_when_told_to() {
        let batches = ["a", "b", "c"].map(|n| {
            let path = Path::new("/nonexistent").join(n);
            batch(Category::CacheLogs, &path, None)
        });
        let mut calls = 0;
        let result = clean(&batches, true, || {
            calls += 1;
            calls <= 2
        });
        assert_eq!(result.trashed.len(), 2);
    }
}
