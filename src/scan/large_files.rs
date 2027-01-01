use std::collections::HashSet;
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::model::{Batch, Candidate, Category};
use crate::util::{days_since, is_package_dir, last_accessed};

/// Top-level directories under $HOME never worth walking for "large files": already covered by
/// the cache/log scan, or tool/editor install directories.
const SKIP_TOP_LEVEL: &[&str] = &[
    "Library",
    ".Trash",
    ".nvm",
    ".npm",
    ".cargo",
    ".rustup",
    ".volta",
    ".asdf",
    ".pyenv",
    ".rbenv",
    ".gem",
    ".cache",
    ".vscode",
    ".vscode-server",
];

const MIN_SIZE: u64 = 50 * 1024 * 1024; // 50 MiB
const TOP_N: usize = 50;
const OLD_THRESHOLD_DAYS: u64 = 180;

fn display_path(home: &Path, path: &Path) -> String {
    path.strip_prefix(home)
        .map(|rel| format!("~/{}", rel.display()))
        .unwrap_or_else(|_| path.display().to_string())
}

/// Finds the biggest individual files anywhere under `home`, skipping anything already
/// classified by the cache/log or dev-clutter scans (`claimed`) to avoid double-counting.
pub fn scan_large_files(home: &Path, claimed: &HashSet<PathBuf>) -> Vec<Batch> {
    let walker = WalkDir::new(home)
        .min_depth(1)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 1 {
                let name = e.file_name().to_string_lossy();
                if SKIP_TOP_LEVEL.contains(&name.as_ref()) {
                    return false;
                }
            }
            if e.file_type().is_dir() && is_package_dir(e.path()) {
                return false;
            }
            !claimed.contains(e.path())
        });

    let mut files: Vec<Candidate> = Vec::new();
    for entry in walker {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if meta.len() < MIN_SIZE {
            continue;
        }
        files.push(Candidate {
            path: entry.path().to_path_buf(),
            size: meta.len(),
            is_dir: false,
            last_accessed: last_accessed(entry.path()),
        });
    }

    files.sort_by_key(|f| std::cmp::Reverse(f.size));
    files.truncate(TOP_N);

    files
        .into_iter()
        .map(|c| {
            let age_note = c
                .last_accessed
                .map(days_since)
                .filter(|&d| d > OLD_THRESHOLD_DAYS)
                .map(|d| format!("Not accessed in {d} days."));
            Batch {
                category: Category::LargeOld,
                label: display_path(home, &c.path),
                items: vec![c],
                keep: None,
                selected: false,
                note: age_note,
                irreplaceable: false,
            }
        })
        .collect()
}
