use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Debug, Clone)]
pub struct Candidate {
    pub path: PathBuf,
    pub size: u64,
    pub is_dir: bool,
    pub last_accessed: Option<SystemTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DevKind {
    NodeModules,
    RustTarget,
    BuildDir,
    PythonEnv,
    GitRepo,
}

impl DevKind {
    pub fn label(&self) -> &'static str {
        match self {
            DevKind::NodeModules => "node_modules",
            DevKind::RustTarget => "Rust target/",
            DevKind::BuildDir => "build/dist",
            DevKind::PythonEnv => "Python venv/__pycache__",
            DevKind::GitRepo => ".git (consider `git gc`)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    CacheLogs,
    DevClutter(DevKind),
    LargeOld,
    Duplicates,
}

impl Category {
    pub fn title(&self) -> String {
        match self {
            Category::CacheLogs => "Caches & Logs".to_string(),
            Category::DevClutter(k) => format!("Dev clutter — {}", k.label()),
            Category::LargeOld => "Large & Old Files".to_string(),
            Category::Duplicates => "Duplicate Files".to_string(),
        }
    }

    /// Whether this category is safe to auto-select with "select all safe".
    pub fn is_low_risk(&self) -> bool {
        match self {
            Category::CacheLogs => true,
            Category::DevClutter(k) => !matches!(k, DevKind::GitRepo),
            Category::LargeOld => false,
            Category::Duplicates => false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Batch {
    pub category: Category,
    pub label: String,
    pub items: Vec<Candidate>,
    /// For duplicate groups: the file that is kept (not offered for deletion).
    pub keep: Option<PathBuf>,
    pub selected: bool,
    pub note: Option<String>,
    /// Contents can't be regenerated (e.g. device backups), so "select all safe" must skip it even
    /// when its category is otherwise low risk.
    pub irreplaceable: bool,
}

impl Batch {
    pub fn total_size(&self) -> u64 {
        self.items.iter().map(|c| c.size).sum()
    }

    /// Whether this batch can be selected at all. `.git` directories are only ever reported.
    pub fn is_deletable(&self) -> bool {
        self.category != Category::DevClutter(DevKind::GitRepo)
    }

    /// Whether "select all safe" may pick this batch.
    pub fn is_low_risk(&self) -> bool {
        self.category.is_low_risk() && !self.irreplaceable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(size: u64) -> Candidate {
        Candidate {
            path: PathBuf::from("/tmp/x"),
            size,
            is_dir: false,
            last_accessed: None,
        }
    }

    #[test]
    fn total_size_sums_all_items() {
        let batch = Batch {
            category: Category::CacheLogs,
            label: "test".into(),
            items: vec![candidate(100), candidate(250)],
            keep: None,
            selected: false,
            note: None,
            irreplaceable: false,
        };
        assert_eq!(batch.total_size(), 350);
    }

    #[test]
    fn irreplaceable_batch_is_not_low_risk() {
        let mut batch = Batch {
            category: Category::CacheLogs,
            label: "test".into(),
            items: vec![candidate(100)],
            keep: None,
            selected: false,
            note: None,
            irreplaceable: false,
        };
        assert!(batch.is_low_risk());
        batch.irreplaceable = true;
        assert!(!batch.is_low_risk());
    }

    #[test]
    fn git_repos_are_not_low_risk() {
        assert!(!Category::DevClutter(DevKind::GitRepo).is_low_risk());
        assert!(Category::DevClutter(DevKind::NodeModules).is_low_risk());
        assert!(Category::CacheLogs.is_low_risk());
        assert!(!Category::LargeOld.is_low_risk());
        assert!(!Category::Duplicates.is_low_risk());
    }
}
