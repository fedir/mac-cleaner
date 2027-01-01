use std::path::{Path, PathBuf};

use crate::model::{Batch, Candidate, DevKind};
use crate::util::{dir_sizes, last_accessed};

fn sibling_exists(dir: &Path, filename: &str) -> bool {
    dir.parent().is_some_and(|p| p.join(filename).is_file())
}

fn is_python_venv(dir: &Path) -> bool {
    dir.join("pyvenv.cfg").is_file()
}

/// Classify a directory entry name as dev clutter, if applicable. Returns `None` if the
/// directory should just be walked into normally (not a match, not a reason to prune).
pub(super) fn classify(name: &str, path: &Path) -> Option<DevKind> {
    match name {
        "node_modules" => Some(DevKind::NodeModules),
        "target" if sibling_exists(path, "Cargo.toml") => Some(DevKind::RustTarget),
        "build" | "dist" | ".next" if sibling_exists(path, "package.json") => {
            Some(DevKind::BuildDir)
        }
        ".venv" | "venv" if is_python_venv(path) => Some(DevKind::PythonEnv),
        "__pycache__" => Some(DevKind::PythonEnv),
        ".git" => Some(DevKind::GitRepo),
        _ => None,
    }
}

/// Walk upward from `start` looking for a manifest file, returning the directory that contains it
/// as a friendly "project root" name. Falls back to `start`'s own parent if nothing is found.
fn project_root(start: &Path) -> PathBuf {
    let manifests = ["package.json", "Cargo.toml", "pyproject.toml", "go.mod"];
    let mut dir = start.parent();
    for _ in 0..6 {
        let Some(d) = dir else { break };
        if manifests.iter().any(|m| d.join(m).is_file()) {
            return d.to_path_buf();
        }
        dir = d.parent();
    }
    start
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| start.to_path_buf())
}

fn display_path(home: &Path, path: &Path) -> String {
    path.strip_prefix(home)
        .map(|rel| format!("~/{}", rel.display()))
        .unwrap_or_else(|_| path.display().to_string())
}

/// Turns the clutter directories found by `walk_home` into batches.
pub fn clutter_batches(home: &Path, clutter: Vec<(DevKind, PathBuf)>) -> Vec<Batch> {
    let paths: Vec<&Path> = clutter.iter().map(|(_, path)| path.as_path()).collect();
    let sizes = dir_sizes(&paths);

    clutter
        .into_iter()
        .zip(sizes)
        .map(|((kind, path), size)| {
            let root = project_root(&path);
            let project_name = root
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let label = format!(
                "{} — {} ({})",
                kind.label(),
                project_name,
                display_path(home, &path)
            );
            let note = matches!(kind, DevKind::GitRepo)
                .then(|| "Reported only — run `git gc` instead of deleting .git.".to_string());
            Batch {
                category: crate::model::Category::DevClutter(kind),
                label,
                items: vec![Candidate {
                    path: path.clone(),
                    size,
                    is_dir: true,
                    last_accessed: last_accessed(&path),
                }],
                keep: None,
                selected: false,
                note,
                irreplaceable: false,
            }
        })
        .filter(|b| b.total_size() > 0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("mac-cleaner-test-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            TempDir(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn rust_target_only_matches_next_to_cargo_toml() {
        let tmp = TempDir::new("rust-target");
        fs::write(tmp.0.join("Cargo.toml"), "[package]").unwrap();
        let target = tmp.0.join("target");
        fs::create_dir(&target).unwrap();
        assert_eq!(classify("target", &target), Some(DevKind::RustTarget));
    }

    #[test]
    fn target_without_cargo_toml_is_not_flagged() {
        let tmp = TempDir::new("plain-target");
        let target = tmp.0.join("target");
        fs::create_dir(&target).unwrap();
        assert_eq!(classify("target", &target), None);
    }

    #[test]
    fn node_modules_always_matches() {
        let tmp = TempDir::new("node-modules");
        let nm = tmp.0.join("node_modules");
        fs::create_dir(&nm).unwrap();
        assert_eq!(classify("node_modules", &nm), Some(DevKind::NodeModules));
    }

    #[test]
    fn venv_requires_pyvenv_cfg() {
        let tmp = TempDir::new("venv");
        let venv = tmp.0.join(".venv");
        fs::create_dir(&venv).unwrap();
        assert_eq!(classify(".venv", &venv), None);
        fs::write(venv.join("pyvenv.cfg"), "").unwrap();
        assert_eq!(classify(".venv", &venv), Some(DevKind::PythonEnv));
    }

    #[test]
    fn project_root_finds_nearest_manifest() {
        let tmp = TempDir::new("project-root");
        let project = tmp.0.join("my-app");
        let nm = project.join("node_modules");
        fs::create_dir_all(&nm).unwrap();
        fs::write(project.join("package.json"), "{}").unwrap();
        assert_eq!(project_root(&nm), project);
    }
}
