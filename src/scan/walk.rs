use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Mutex;

use rayon::Scope;

use crate::model::{Candidate, DevKind};
use crate::util::{is_package_dir, DIRS_LISTED};

use super::dev_clutter::classify;

/// Top-level directories under $HOME that are never walked: already covered by the cache/log scan,
/// or tool/editor install directories whose internal `node_modules`/`dist` folders are not safe to
/// suggest deleting (e.g. removing `~/.nvm/.../node_modules` breaks npm itself).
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

/// Top-level directories searched for large files but not for dev clutter.
const MEDIA_TOP_LEVEL: &[&str] = &["Pictures", "Music", "Movies"];

const MIN_LARGE_SIZE: u64 = 50 * 1024 * 1024; // 50 MiB

#[derive(Default)]
pub struct HomeWalk {
    pub clutter: Vec<(DevKind, PathBuf)>,
    /// Every large file outside the clutter directories, biggest first.
    pub large: Vec<Candidate>,
}

/// Finds dev clutter and large files in a single parallel walk, since listing directories is by
/// far the slowest part of a scan. Doesn't descend into clutter or macOS packages.
pub fn walk_home(home: &Path) -> HomeWalk {
    let found = Mutex::new(HomeWalk::default());
    rayon::scope(|scope| visit(scope, home, true, true, &found));

    // Threads finish in any order; sort so that results are stable between scans.
    let mut found = found.into_inner().unwrap();
    found.clutter.sort_by(|a, b| a.1.cmp(&b.1));
    found
        .large
        .sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    found
}

fn visit<'s>(
    scope: &Scope<'s>,
    dir: &Path,
    is_home: bool,
    find_clutter: bool,
    found: &'s Mutex<HomeWalk>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    DIRS_LISTED.fetch_add(1, Ordering::Relaxed);
    for entry in entries.flatten() {
        // Neither of these follows symlinks.
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_file() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.len() >= MIN_LARGE_SIZE {
                found.lock().unwrap().large.push(Candidate {
                    path: entry.path(),
                    size: meta.len(),
                    is_dir: false,
                    last_accessed: meta.accessed().or_else(|_| meta.modified()).ok(),
                });
            }
        } else if file_type.is_dir() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if is_home && SKIP_TOP_LEVEL.contains(&name.as_ref()) {
                continue;
            }
            let path = entry.path();
            if is_package_dir(&path) {
                continue;
            }
            let find_clutter =
                find_clutter && !(is_home && MEDIA_TOP_LEVEL.contains(&name.as_ref()));
            if find_clutter {
                if let Some(kind) = classify(&name, &path) {
                    found.lock().unwrap().clutter.push((kind, path));
                    continue;
                }
            }
            scope.spawn(move |scope| visit(scope, &path, false, find_clutter, found));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_clutter_and_large_files_in_one_walk() {
        let home =
            std::env::temp_dir().join(format!("mac-cleaner-test-walk-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        for file in [
            "video.mov",
            "Lab/app/node_modules/dep/big.bin",
            "Lab/app/node_modules/dep/node_modules/x/big.bin",
            "Lab/Tool.app/big.bin",
            "Library/big.bin",
            ".nvm/node_modules/big.bin",
            "Movies/node_modules/big.bin",
        ] {
            let path = home.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            // Sparse, so this takes no real disk space.
            let file = fs::File::create(path).unwrap();
            file.set_len(MIN_LARGE_SIZE).unwrap();
        }
        fs::write(home.join("small.txt"), b"small").unwrap();

        let found = walk_home(&home);
        let _ = fs::remove_dir_all(&home);

        let clutter = home.join("Lab/app/node_modules");
        assert_eq!(found.clutter, [(DevKind::NodeModules, clutter)]);
        let large: Vec<_> = found.large.into_iter().map(|c| c.path).collect();
        assert_eq!(
            large,
            [
                home.join("Movies/node_modules/big.bin"),
                home.join("video.mov")
            ]
        );
    }
}
