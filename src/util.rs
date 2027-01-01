use std::fs;
use std::path::Path;
use std::time::SystemTime;

use walkdir::WalkDir;

/// Recursively sums the size of all files under `path` (or returns the file size if `path` is a file).
/// Unreadable entries (permission denied, broken symlinks) are skipped rather than failing the scan.
pub fn dir_size(path: &Path) -> u64 {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.is_file() {
            return meta.len();
        }
    }
    WalkDir::new(path)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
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
