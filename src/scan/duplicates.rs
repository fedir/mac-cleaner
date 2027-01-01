use std::collections::HashMap;
use std::fs::{File, Metadata};
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use humansize::{format_size, BINARY};
use rayon::prelude::*;
use walkdir::WalkDir;

use crate::model::{Batch, Candidate, Category};
use crate::util::is_package_dir;

use super::dev_clutter::classify;

/// User-content directories worth de-duplicating. Scoped deliberately (rather than the whole
/// home dir) because hashing every file on disk would be far too slow for an interactive scan.
const SCOPE_DIRS: &[&str] = &["Downloads", "Desktop", "Documents", "Pictures", "Movies"];

/// Scope for the standalone "Downloads duplicates" mode.
const DOWNLOADS_ONLY: &[&str] = &["Downloads"];

/// A file found by the walk. Timestamps are captured here, before hashing opens the file, since
/// reading it can update its access time.
#[derive(Debug, Clone)]
struct FoundFile {
    path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    accessed: Option<SystemTime>,
}

impl FoundFile {
    fn new(path: PathBuf, meta: &Metadata) -> Self {
        FoundFile {
            path,
            size: meta.len(),
            modified: meta.modified().ok(),
            created: meta.created().ok(),
            accessed: meta.accessed().ok(),
        }
    }
}

/// Directories whose files must not be treated as loose user content: macOS packages (e.g. a
/// Photos library), git checkouts, and dev clutter such as `node_modules`. Identical files in
/// there are normal, and removing one breaks whatever owns the directory.
fn is_managed_dir(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    is_package_dir(path) || path.join(".git").exists() || classify(&name, path).is_some()
}

fn hash_file(path: &Path) -> io::Result<blake3::Hash> {
    let mut hasher = blake3::Hasher::new();
    let mut reader = BufReader::new(File::open(path)?);
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize())
}

/// Byte-for-byte comparison, used as a final check after a hash match. A BLAKE3 collision is
/// astronomically unlikely, but this is a delete-adjacent feature, so we verify content directly
/// rather than trust the hash alone.
fn files_identical(a: &Path, b: &Path) -> io::Result<bool> {
    let mut ra = BufReader::new(File::open(a)?);
    let mut rb = BufReader::new(File::open(b)?);
    let mut bufa = [0u8; 64 * 1024];
    let mut bufb = [0u8; 64 * 1024];
    loop {
        let na = ra.read(&mut bufa)?;
        let nb = rb.read(&mut bufb)?;
        if na != nb || bufa[..na] != bufb[..nb] {
            return Ok(false);
        }
        if na == 0 {
            return Ok(true);
        }
    }
}

/// Splits a same-hash group into subgroups of files that are actually byte-identical. In the
/// overwhelming common case this returns a single subgroup containing everything; it only
/// produces more than one if a hash collision was filtering false positives.
fn verify_identical_subgroups(files: Vec<FoundFile>) -> Vec<Vec<FoundFile>> {
    let mut remaining = files;
    let mut subgroups = Vec::new();
    while let Some(representative) = remaining.first().cloned() {
        let (matched, rest): (Vec<_>, Vec<_>) = remaining
            .into_iter()
            .partition(|f| files_identical(&representative.path, &f.path).unwrap_or(false));
        subgroups.push(matched);
        remaining = rest;
    }
    subgroups
}

fn display_path(home: &Path, path: &Path) -> String {
    path.strip_prefix(home)
        .map(|rel| format!("~/{}", rel.display()))
        .unwrap_or_else(|_| path.display().to_string())
}

pub fn scan_duplicates(home: &Path) -> Vec<Batch> {
    scan_duplicates_in(home, SCOPE_DIRS)
}

/// Same as `scan_duplicates`, but only within `~/Downloads` — used by the standalone
/// "Downloads duplicates" mode.
pub fn scan_downloads_duplicates(home: &Path) -> Vec<Batch> {
    scan_duplicates_in(home, DOWNLOADS_ONLY)
}

fn scan_duplicates_in(home: &Path, scope_dirs: &[&str]) -> Vec<Batch> {
    let mut by_size: HashMap<u64, Vec<FoundFile>> = HashMap::new();

    for scope in scope_dirs {
        let root = home.join(scope);
        if !root.is_dir() {
            continue;
        }
        let walker = WalkDir::new(&root).into_iter().filter_entry(|e| {
            e.depth() == 0 || !e.file_type().is_dir() || !is_managed_dir(e.path())
        });
        for entry in walker.filter_map(|e| e.ok()) {
            if !entry.file_type().is_file() {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.len() == 0 {
                continue;
            }
            by_size
                .entry(meta.len())
                .or_default()
                .push(FoundFile::new(entry.path().to_path_buf(), &meta));
        }
    }

    // Only hash files that share a size with at least one other file — true duplicates must match size first.
    let hashed: Vec<(blake3::Hash, FoundFile)> = by_size
        .into_values()
        .filter(|files| files.len() > 1)
        .flatten()
        .collect::<Vec<_>>()
        .into_par_iter()
        .filter_map(|f| hash_file(&f.path).ok().map(|h| (h, f)))
        .collect();

    let mut by_hash: HashMap<blake3::Hash, Vec<FoundFile>> = HashMap::new();
    for (hash, file) in hashed {
        by_hash.entry(hash).or_default().push(file);
    }

    by_hash
        .into_iter()
        .filter(|(_, files)| files.len() > 1)
        .flat_map(|(_, files)| verify_identical_subgroups(files))
        .filter(|files| files.len() > 1)
        .map(|files| build_duplicate_batch(home, files))
        .filter(|b| !b.items.is_empty())
        .collect()
}

/// Picks the copy to keep (the oldest by modified, then created time) and turns the rest into a
/// `Batch` of deletable duplicates. Split out from `scan_duplicates` so the grouping logic can
/// be unit-tested without touching the filesystem.
fn build_duplicate_batch(home: &Path, mut files: Vec<FoundFile>) -> Batch {
    // Copies often share timestamps; the shortest name then wins, so "a.txt" beats "a (1).txt".
    files.sort_by(|a, b| {
        let key = |f: &FoundFile| (f.modified, f.created, f.path.as_os_str().len());
        key(a).cmp(&key(b)).then_with(|| a.path.cmp(&b.path))
    });
    let FoundFile {
        path: keep_path,
        size,
        ..
    } = files[0].clone();
    let dupes: Vec<Candidate> = files[1..]
        .iter()
        .map(|f| Candidate {
            path: f.path.clone(),
            size: f.size,
            is_dir: false,
            last_accessed: f.accessed,
        })
        .collect();
    let name = keep_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    Batch {
        category: Category::Duplicates,
        label: format!(
            "{} ({} duplicate {}, {} each, keeping {})",
            name,
            dupes.len(),
            if dupes.len() == 1 { "copy" } else { "copies" },
            format_size(size, BINARY),
            display_path(home, &keep_path)
        ),
        items: dupes,
        keep: Some(keep_path),
        selected: false,
        note: None,
        irreplaceable: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn found(
        path: impl Into<PathBuf>,
        modified: Option<SystemTime>,
        accessed: Option<SystemTime>,
    ) -> FoundFile {
        FoundFile {
            path: path.into(),
            size: 100,
            modified,
            created: modified,
            accessed,
        }
    }

    #[test]
    fn equal_timestamps_keep_the_shortest_name() {
        let time = Some(SystemTime::now());
        let files = vec![
            found("/home/user/Downloads/a (1).txt", time, time),
            found("/home/user/Downloads/a.txt", time, time),
        ];
        let batch = build_duplicate_batch(Path::new("/home/user"), files);
        assert_eq!(
            batch.keep,
            Some(PathBuf::from("/home/user/Downloads/a.txt"))
        );
    }

    #[test]
    fn keeps_oldest_copy() {
        let home = PathBuf::from("/home/user");
        let now = SystemTime::now();
        let hours_ago = |h: u64| Some(now - Duration::from_secs(h * 3600));
        // Access times run opposite to modification times: they must not affect the choice.
        let files = vec![
            found("/home/user/Downloads/old.zip", hours_ago(1), hours_ago(2)),
            found("/home/user/Downloads/new.zip", hours_ago(0), hours_ago(3)),
            found("/home/user/Downloads/older.zip", hours_ago(2), hours_ago(1)),
        ];

        let batch = build_duplicate_batch(&home, files);

        assert_eq!(
            batch.keep,
            Some(PathBuf::from("/home/user/Downloads/older.zip"))
        );
        assert_eq!(batch.items.len(), 2);
        assert!(batch
            .items
            .iter()
            .all(|c| c.path != Path::new("/home/user/Downloads/older.zip")));
        assert_eq!(batch.total_size(), 200);
    }

    struct TempFile(PathBuf);

    impl TempFile {
        fn new(name: &str, contents: &[u8]) -> Self {
            let path = std::env::temp_dir().join(format!(
                "mac-cleaner-test-{name}-{}-{}",
                std::process::id(),
                name
            ));
            std::fs::write(&path, contents).unwrap();
            TempFile(path)
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn files_identical_detects_matching_content() {
        let a = TempFile::new("ident-a", b"hello world");
        let b = TempFile::new("ident-b", b"hello world");
        assert!(files_identical(&a.0, &b.0).unwrap());
    }

    #[test]
    fn files_identical_detects_different_content_same_length() {
        let a = TempFile::new("diff-a", b"hello world");
        let b = TempFile::new("diff-b", b"HELLO WORLD");
        assert!(!files_identical(&a.0, &b.0).unwrap());
    }

    #[test]
    fn verify_identical_subgroups_splits_on_hash_collision() {
        // Simulates a hash collision: same (fake) hash bucket, but content actually differs.
        let a = TempFile::new("collide-a", b"content-a");
        let b = TempFile::new("collide-b", b"content-a");
        let c = TempFile::new("collide-c", b"content-c");

        let files = vec![
            found(a.0.clone(), None, None),
            found(b.0.clone(), None, None),
            found(c.0.clone(), None, None),
        ];
        let subgroups = verify_identical_subgroups(files);

        assert_eq!(subgroups.len(), 2);
        let sizes: Vec<usize> = subgroups.iter().map(|g| g.len()).collect();
        assert!(sizes.contains(&2) && sizes.contains(&1));
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "mac-cleaner-test-home-{name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            TempDir(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn managed_directories_are_not_searched() {
        let home = TempDir::new("managed");
        for dir in [
            "Pictures/Photos Library.photoslibrary/originals",
            "Documents/app/node_modules/pkg",
            "Documents/checkout/src",
            "Documents/checkout/.git",
        ] {
            let dir = home.0.join(dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("a"), b"same content").unwrap();
            std::fs::write(dir.join("b"), b"same content").unwrap();
        }
        assert!(scan_duplicates(&home.0).is_empty());
    }

    #[test]
    fn downloads_only_scope_ignores_other_directories() {
        let home = TempDir::new("scope");
        let downloads = home.0.join("Downloads");
        let desktop = home.0.join("Desktop");
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&desktop).unwrap();

        std::fs::write(downloads.join("a.txt"), b"same content").unwrap();
        std::fs::write(downloads.join("a (1).txt"), b"same content").unwrap();
        std::fs::write(desktop.join("b.txt"), b"other content").unwrap();
        std::fs::write(desktop.join("b (1).txt"), b"other content").unwrap();

        let full = scan_duplicates_in(&home.0, SCOPE_DIRS);
        assert_eq!(
            full.len(),
            2,
            "both Downloads and Desktop pairs should be found in the full scope"
        );

        let downloads_only = scan_downloads_duplicates(&home.0);
        assert_eq!(
            downloads_only.len(),
            1,
            "only the Downloads pair should be found"
        );
        assert!(downloads_only[0]
            .keep
            .as_ref()
            .unwrap()
            .starts_with(&downloads));
    }
}
