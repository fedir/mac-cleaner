use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::cleaner::REPORT_DIR;
use crate::model::{Batch, Candidate, Category};
use crate::util::{dir_sizes, last_accessed};

/// Each immediate child of `dir` becomes its own candidate batch, labeled by its filename.
fn list_children(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).collect())
        .unwrap_or_default()
}

fn brew_cache_dir() -> Option<PathBuf> {
    let out = Command::new("brew").arg("--cache").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8(out.stdout).ok()?;
    let p = PathBuf::from(s.trim());
    if p.exists() {
        Some(p)
    } else {
        None
    }
}

fn make_batch(
    category: Category,
    label: String,
    path: PathBuf,
    note: Option<String>,
    size: u64,
) -> Option<Batch> {
    if size == 0 {
        return None;
    }
    let candidate = Candidate {
        path: path.clone(),
        size,
        is_dir: path.is_dir(),
        last_accessed: last_accessed(&path),
    };
    Some(Batch {
        category,
        label,
        items: vec![candidate],
        keep: None,
        selected: false,
        note,
        irreplaceable: false,
    })
}

pub fn scan_cache_logs(home: &Path) -> Vec<Batch> {
    let mut targets: Vec<(String, PathBuf, Option<String>)> = Vec::new();

    for child in list_children(&home.join("Library/Caches")) {
        let name = child
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        targets.push((format!("App cache — {name}"), child, None));
    }
    let own_reports = home.join(REPORT_DIR);
    for child in list_children(&home.join("Library/Logs")) {
        if child == own_reports {
            continue;
        }
        let name = child
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        targets.push((format!("App logs — {name}"), child, None));
    }

    let xcode_derived = home.join("Library/Developer/Xcode/DerivedData");
    targets.push((
        "Xcode DerivedData".to_string(),
        xcode_derived,
        Some("Safe to delete; Xcode regenerates this on next build.".to_string()),
    ));
    let xcode_archives = home.join("Library/Developer/Xcode/Archives");
    targets.push((
        "Xcode Archives".to_string(),
        xcode_archives.clone(),
        Some(
            "Old app archives — check you don't need them for re-submission before deleting."
                .to_string(),
        ),
    ));
    let sim_devices = home.join("Library/Developer/CoreSimulator/Devices");
    targets.push((
        "iOS Simulator devices".to_string(),
        sim_devices,
        Some(
            "Simulator disk images; safe to delete, Xcode recreates devices as needed.".to_string(),
        ),
    ));
    let ios_backups = home.join("Library/Application Support/MobileSync/Backup");
    for child in list_children(&ios_backups) {
        let name = child
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        targets.push((
            format!("iOS device backup — {name}"),
            child,
            Some("An iPhone/iPad backup. Make sure you don't still need it.".to_string()),
        ));
    }

    let npm_cache = home.join(".npm/_cacache");
    targets.push(("npm cache".to_string(), npm_cache, None));
    // Only the store: the parent is PNPM_HOME, which holds pnpm itself and global packages.
    let pnpm_store = home.join("Library/pnpm/store");
    targets.push(("pnpm store".to_string(), pnpm_store, None));
    let yarn_cache = home.join("Library/Caches/Yarn");
    targets.push(("Yarn cache".to_string(), yarn_cache, None));

    if let Some(brew_cache) = brew_cache_dir() {
        targets.push(("Homebrew cache".to_string(), brew_cache, None));
    }

    // Yarn's and Homebrew's caches normally live in ~/Library/Caches, so they are found twice.
    // Walk in reverse to keep the later, specifically labeled entry.
    let mut seen = HashSet::new();
    targets.reverse();
    targets.retain(|(_, path, _)| {
        seen.insert(fs::canonicalize(path).unwrap_or_else(|_| path.clone()))
    });

    let paths: Vec<&Path> = targets.iter().map(|(_, path, _)| path.as_path()).collect();
    let sizes = dir_sizes(&paths);

    targets
        .into_iter()
        .zip(sizes)
        .filter_map(|((label, path, note), size)| {
            let irreplaceable = path == xcode_archives || path.starts_with(&ios_backups);
            make_batch(Category::CacheLogs, label, path, note, size)
                .map(|b| Batch { irreplaceable, ..b })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempHome(PathBuf);

    impl TempHome {
        /// Creates a home directory containing a small file at each of the given relative paths.
        fn new(name: &str, files: &[&str]) -> Self {
            let root = std::env::temp_dir().join(format!(
                "mac-cleaner-test-categories-{name}-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&root);
            for file in files {
                let path = root.join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, b"data").unwrap();
            }
            TempHome(root)
        }

        fn find(&self, batches: &[Batch], rel: &str) -> Vec<Batch> {
            let path = self.0.join(rel);
            batches
                .iter()
                .filter(|b| b.items[0].path == path)
                .cloned()
                .collect()
        }
    }

    impl Drop for TempHome {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn pnpm_home_itself_is_not_offered() {
        let home = TempHome::new("pnpm", &["Library/pnpm/pnpm", "Library/pnpm/store/v3/x"]);
        let batches = scan_cache_logs(&home.0);
        assert!(home.find(&batches, "Library/pnpm").is_empty());
        assert_eq!(home.find(&batches, "Library/pnpm/store").len(), 1);
    }

    #[test]
    fn trash_is_not_offered() {
        let home = TempHome::new("trash", &[".Trash/x"]);
        let batches = scan_cache_logs(&home.0);
        assert!(home.find(&batches, ".Trash").is_empty());
    }

    #[test]
    fn cache_with_its_own_entry_is_listed_once() {
        let home = TempHome::new("yarn", &["Library/Caches/Yarn/x"]);
        let found = home.find(&scan_cache_logs(&home.0), "Library/Caches/Yarn");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].label, "Yarn cache");
    }

    #[test]
    fn own_reports_are_not_offered() {
        let home = TempHome::new(
            "reports",
            &["Library/Logs/mac-cleaner/x", "Library/Logs/other/x"],
        );
        let batches = scan_cache_logs(&home.0);
        assert!(home.find(&batches, REPORT_DIR).is_empty());
        assert_eq!(home.find(&batches, "Library/Logs/other").len(), 1);
    }

    #[test]
    fn backups_and_archives_are_not_low_risk() {
        let backup = "Library/Application Support/MobileSync/Backup/device";
        let archives = "Library/Developer/Xcode/Archives";
        let derived = "Library/Developer/Xcode/DerivedData";
        let home = TempHome::new(
            "risk",
            &[
                &format!("{backup}/x"),
                &format!("{archives}/x"),
                &format!("{derived}/x"),
            ],
        );
        let batches = scan_cache_logs(&home.0);
        assert!(!home.find(&batches, backup)[0].is_low_risk());
        assert!(!home.find(&batches, archives)[0].is_low_risk());
        assert!(home.find(&batches, derived)[0].is_low_risk());
    }
}
