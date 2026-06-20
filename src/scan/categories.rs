use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use rayon::prelude::*;

use crate::model::{Batch, Candidate, Category};
use crate::util::{dir_size, last_accessed};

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
) -> Option<Batch> {
    let size = dir_size(&path);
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
    for child in list_children(&home.join("Library/Logs")) {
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
        xcode_archives,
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
    let pnpm_store = home.join("Library/pnpm");
    targets.push(("pnpm store".to_string(), pnpm_store, None));
    let yarn_cache = home.join("Library/Caches/Yarn");
    targets.push(("Yarn cache".to_string(), yarn_cache, None));

    if let Some(brew_cache) = brew_cache_dir() {
        targets.push(("Homebrew cache".to_string(), brew_cache, None));
    }

    let trash = home.join(".Trash");
    targets.push((
        "Trash (already deleted files)".to_string(),
        trash,
        Some("Emptying this permanently deletes what's already in the Trash.".to_string()),
    ));

    targets
        .into_par_iter()
        .filter_map(|(label, path, note)| make_batch(Category::CacheLogs, label, path, note))
        .collect()
}
