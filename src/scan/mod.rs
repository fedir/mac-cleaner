use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::model::Batch;

pub mod categories;
pub mod dev_clutter;
pub mod duplicates;
pub mod large_files;
pub mod walk;

pub use duplicates::scan_downloads_duplicates;

fn item_paths(batches: &[Batch]) -> HashSet<PathBuf> {
    batches
        .iter()
        .flat_map(|b| b.items.iter().map(|c| c.path.clone()))
        .collect()
}

/// Runs every scanner, making sure no path is offered by more than one of them.
pub fn scan_all(home: &Path) -> Vec<Batch> {
    let (mut batches, found) = rayon::join(
        || categories::scan_cache_logs(home),
        || walk::walk_home(home),
    );
    batches.extend(dev_clutter::clutter_batches(home, found.clutter));

    // The walk recorded access times before the duplicate scan, because hashing can update them and
    // the "not accessed in N days" note relies on them.
    let mut large = large_files::large_file_batches(home, found.large, &item_paths(&batches));
    let duplicates = duplicates::scan_duplicates(home);
    let redundant = item_paths(&duplicates);
    large.retain(|b| !b.items.iter().any(|c| redundant.contains(&c.path)));

    batches.extend(large);
    batches.extend(duplicates);
    batches
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Category;
    use std::fs;

    #[test]
    fn large_duplicate_is_offered_once() {
        let home =
            std::env::temp_dir().join(format!("mac-cleaner-test-scan-all-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let downloads = home.join("Downloads");
        fs::create_dir_all(&downloads).unwrap();
        for name in ["a.bin", "a (1).bin"] {
            // Sparse, so this takes no real disk space.
            let file = fs::File::create(downloads.join(name)).unwrap();
            file.set_len(51 * 1024 * 1024).unwrap();
        }

        let batches = scan_all(&home);
        let _ = fs::remove_dir_all(&home);

        let of = |cat| -> Vec<&Batch> { batches.iter().filter(|b| b.category == cat).collect() };
        let (large, duplicates) = (of(Category::LargeOld), of(Category::Duplicates));
        assert_eq!(large.len(), 1);
        assert_eq!(duplicates.len(), 1);
        assert_eq!(Some(&large[0].items[0].path), duplicates[0].keep.as_ref());
    }
}
