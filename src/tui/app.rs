use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Instant;

use crate::cleaner::{self, CleanResult};
use crate::model::{Batch, Category};

use super::ScanMode;

pub enum Screen {
    Scanning,
    Results,
    Confirm,
    Done,
}

#[derive(Clone, Copy)]
pub enum Row {
    Header(Category),
    Item(usize),
}

pub struct App {
    pub screen: Screen,
    pub home: PathBuf,
    pub mode: ScanMode,
    pub batches: Vec<Batch>,
    pub collapsed: HashSet<Category>,
    pub rows: Vec<Row>,
    pub cursor: usize,
    pub spinner_frame: usize,
    pub scan_started: Instant,
    pub dry_run: bool,
    pub done_summary: Option<CleanResult>,
    pub report_path: Option<PathBuf>,
    pub should_quit: bool,
}

const SPINNER: &[char] = &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

impl App {
    pub fn new(home: PathBuf, dry_run: bool, mode: ScanMode) -> Self {
        App {
            screen: Screen::Scanning,
            home,
            mode,
            batches: Vec::new(),
            collapsed: HashSet::new(),
            rows: Vec::new(),
            cursor: 0,
            spinner_frame: 0,
            scan_started: Instant::now(),
            dry_run,
            done_summary: None,
            report_path: None,
            should_quit: false,
        }
    }

    pub fn spinner_char(&self) -> char {
        SPINNER[self.spinner_frame % SPINNER.len()]
    }

    /// Message shown on the Results screen when the scan found nothing at all.
    pub fn empty_message(&self) -> &'static str {
        match self.mode {
            ScanMode::DownloadsDuplicatesOnly => "No duplicate files found in ~/Downloads.",
            ScanMode::Full => "No cleanup candidates found — your home directory is already clean!",
        }
    }

    pub fn tick(&mut self) {
        self.spinner_frame = self.spinner_frame.wrapping_add(1);
    }

    pub fn scan_finished(&mut self, mut batches: Vec<Batch>) {
        batches.sort_by(|a, b| {
            a.category
                .title()
                .cmp(&b.category.title())
                .then(b.total_size().cmp(&a.total_size()))
        });
        self.batches = batches;
        self.rebuild_rows();
        self.screen = Screen::Results;
    }

    pub fn rebuild_rows(&mut self) {
        let mut rows = Vec::new();
        let mut last_category: Option<Category> = None;
        for (idx, batch) in self.batches.iter().enumerate() {
            if last_category != Some(batch.category) {
                rows.push(Row::Header(batch.category));
                last_category = Some(batch.category);
            }
            if !self.collapsed.contains(&batch.category) {
                rows.push(Row::Item(idx));
            }
        }
        self.rows = rows;
        self.cursor = self.cursor.min(self.rows.len().saturating_sub(1));
    }

    pub fn category_total(&self, cat: Category) -> u64 {
        self.batches
            .iter()
            .filter(|b| b.category == cat)
            .map(|b| b.total_size())
            .sum()
    }

    pub fn selected_total(&self) -> u64 {
        self.batches
            .iter()
            .filter(|b| b.selected)
            .map(|b| b.total_size())
            .sum()
    }

    pub fn selected_count(&self) -> usize {
        self.batches.iter().filter(|b| b.selected).count()
    }

    pub fn move_cursor(&mut self, delta: i32) {
        if self.rows.is_empty() {
            return;
        }
        let len = self.rows.len() as i32;
        let new = (self.cursor as i32 + delta).clamp(0, len - 1);
        self.cursor = new as usize;
    }

    pub fn current_row(&self) -> Option<Row> {
        self.rows.get(self.cursor).copied()
    }

    pub fn toggle_at_cursor(&mut self) {
        match self.current_row() {
            Some(Row::Item(idx)) => {
                self.batches[idx].selected = !self.batches[idx].selected;
            }
            Some(Row::Header(cat)) => {
                let any_unselected = self
                    .batches
                    .iter()
                    .any(|b| b.category == cat && !b.selected);
                for b in self.batches.iter_mut().filter(|b| b.category == cat) {
                    b.selected = any_unselected;
                }
            }
            None => {}
        }
    }

    pub fn toggle_collapse_at_cursor(&mut self) {
        if let Some(Row::Header(cat)) = self.current_row() {
            if self.collapsed.contains(&cat) {
                self.collapsed.remove(&cat);
            } else {
                self.collapsed.insert(cat);
            }
            self.rebuild_rows();
        }
    }

    pub fn select_all_safe(&mut self) {
        for b in self.batches.iter_mut().filter(|b| b.category.is_low_risk()) {
            b.selected = true;
        }
    }

    pub fn clear_selection(&mut self) {
        for b in self.batches.iter_mut() {
            b.selected = false;
        }
    }

    pub fn run_clean(&mut self) {
        let result = cleaner::clean(&self.batches, self.dry_run);
        let trashed_paths: HashSet<PathBuf> =
            result.trashed.iter().map(|t| t.path.clone()).collect();
        for b in self.batches.iter_mut() {
            b.items.retain(|c| !trashed_paths.contains(&c.path));
        }
        self.batches.retain(|b| !b.items.is_empty());
        self.rebuild_rows();
        self.report_path = cleaner::write_report(&self.home, &result, self.dry_run).ok();
        self.done_summary = Some(result);
        self.screen = Screen::Done;
    }
}
