use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::SystemTime;

use rayon::Scope;

/// Directories listed by the current scan, shown as live progress.
pub static DIRS_LISTED: AtomicUsize = AtomicUsize::new(0);

/// Total size of the files under each path (or of the file itself), in the same order as `paths`.
/// Unreadable entries are skipped rather than failing the scan, and symlinks inside are not followed.
///
/// All paths share one pool of directory-listing tasks, so a single huge directory is spread over
/// every thread instead of holding up the scan on one.
pub fn dir_sizes(paths: &[&Path]) -> Vec<u64> {
    let totals: Vec<AtomicU64> = paths.iter().map(|_| AtomicU64::new(0)).collect();
    rayon::scope(|scope| {
        for (path, total) in paths.iter().zip(&totals) {
            let path = path.to_path_buf();
            scope.spawn(move |scope| match fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_file() => {
                    total.fetch_add(meta.len(), Ordering::Relaxed);
                }
                _ => add_dir_size(scope, &path, total),
            });
        }
    });
    totals.into_iter().map(AtomicU64::into_inner).collect()
}

fn add_dir_size<'s>(scope: &Scope<'s>, dir: &Path, total: &'s AtomicU64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    DIRS_LISTED.fetch_add(1, Ordering::Relaxed);
    let mut files = 0;
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            let path = entry.path();
            scope.spawn(move |scope| add_dir_size(scope, &path, total));
        } else if file_type.is_file() {
            files += entry.metadata().map_or(0, |m| m.len());
        }
    }
    total.fetch_add(files, Ordering::Relaxed);
}

pub fn last_accessed(path: &Path) -> Option<SystemTime> {
    fs::metadata(path)
        .ok()
        .and_then(|m| m.accessed().or_else(|_| m.modified()).ok())
}

pub fn days_since(time: SystemTime) -> u64 {
    SystemTime::now()
        .duration_since(time)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0)
}

/// Extensions of directories that macOS presents as a single file. Their internals belong to the
/// owning app, and removing individual files from inside one can corrupt it.
const PACKAGE_EXTENSIONS: &[&str] = &[
    "app",
    "aplibrary",
    "band",
    "bundle",
    "fcpbundle",
    "framework",
    "imovielibrary",
    "key",
    "logicx",
    "lrdata",
    "lrlibrary",
    "migratedphotolibrary",
    "musiclibrary",
    "numbers",
    "pages",
    "photolibrary",
    "photoslibrary",
    "rtfd",
    "sparsebundle",
    "theater",
    "tvlibrary",
    "xcodeproj",
];

/// Whether a directory with this path is a macOS package. Callers check that it is a directory.
pub fn is_package_dir(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| PACKAGE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dir_sizes_sums_nested_files_in_order() {
        let root =
            std::env::temp_dir().join(format!("mac-cleaner-test-sizes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("a/b/c")).unwrap();
        fs::write(root.join("a/one"), [0; 10]).unwrap();
        fs::write(root.join("a/b/c/two"), [0; 5]).unwrap();
        fs::write(root.join("file"), [0; 3]).unwrap();
        std::os::unix::fs::symlink(root.join("file"), root.join("a/link")).unwrap();

        let paths = ["file", "missing", "a"].map(|p| root.join(p));
        let sizes = dir_sizes(&paths.each_ref().map(|p| p.as_path()));
        let _ = fs::remove_dir_all(&root);
        assert_eq!(sizes, [3, 0, 15]);
    }
}
