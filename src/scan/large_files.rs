use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::model::{Batch, Candidate, Category};
use crate::util::days_since;

const TOP_N: usize = 50;
const OLD_THRESHOLD_DAYS: u64 = 180;

fn display_path(home: &Path, path: &Path) -> String {
    path.strip_prefix(home)
        .map(|rel| format!("~/{}", rel.display()))
        .unwrap_or_else(|_| path.display().to_string())
}

/// Turns the biggest of the files found by `walk_home` (sorted by size) into batches, skipping
/// anything inside a path that is already offered (`claimed`) to avoid double-counting.
pub fn large_file_batches(
    home: &Path,
    large: Vec<Candidate>,
    claimed: &HashSet<PathBuf>,
) -> Vec<Batch> {
    large
        .into_iter()
        .filter(|c| !c.path.ancestors().any(|a| claimed.contains(a)))
        .take(TOP_N)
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
