use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chrono::Local;
use humansize::{format_size, BINARY};

use crate::model::Batch;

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
    pub bytes_reclaimed: u64,
}

/// Moves every item belonging to a selected batch to the Trash (never permanently deletes).
/// In dry-run mode, nothing is touched — the result reports what *would* have been trashed.
pub fn clean(batches: &[Batch], dry_run: bool) -> CleanResult {
    let mut result = CleanResult {
        trashed: Vec::new(),
        failed: Vec::new(),
        bytes_reclaimed: 0,
    };

    for batch in batches.iter().filter(|b| b.selected) {
        let category = batch.category.title();
        for item in &batch.items {
            let trashed_item = || TrashedItem {
                path: item.path.clone(),
                size: item.size,
                category: category.clone(),
                kept_counterpart: batch.keep.clone(),
            };
            if dry_run {
                result.trashed.push(trashed_item());
                result.bytes_reclaimed += item.size;
                continue;
            }
            match trash::delete(&item.path) {
                Ok(()) => {
                    result.trashed.push(trashed_item());
                    result.bytes_reclaimed += item.size;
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
    let dir = home.join("Library/Logs/mac-cleaner");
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
        "Total: {} reclaimed across {} item(s)\n\n",
        format_size(result.bytes_reclaimed, BINARY),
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
