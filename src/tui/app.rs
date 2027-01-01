use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use ratatui::layout::Rect;

use crate::cleaner::{self, CleanResult};
use crate::model::{Batch, Category};

use super::ScanMode;

pub enum Screen {
    Scanning,
    Results,
    Confirm,
    Cleaning,
    Done,
}

/// A cleanup running on a background thread.
pub struct CleanJob {
    rx: mpsc::Receiver<CleanResult>,
    started_items: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl CleanJob {
    /// How many items have been started so far.
    pub fn progress(&self) -> usize {
        self.started_items.load(Ordering::Relaxed)
    }

    pub fn is_stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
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
    /// First visible row. Kept between frames so the list only scrolls when the cursor reaches an
    /// edge.
    pub offset: usize,
    /// Where the result rows were last drawn, for mouse clicks.
    pub list_area: Rect,
    /// Rows visible in the current list or text, for paging.
    pub page: usize,
    /// First visible line on the Confirm and Done screens.
    pub scroll: usize,
    pub show_help: bool,
    /// One-off feedback for the last key press.
    pub status: Option<&'static str>,
    pub job: Option<CleanJob>,
    /// Number of items the last cleanup set out to process.
    pub clean_total: usize,
    pub scan_started: Instant,
    pub dry_run: bool,
    /// When the last cleanup finished, for the closing animation.
    pub finished_at: Option<Instant>,
    pub done_summary: Option<CleanResult>,
    pub report_path: Option<PathBuf>,
    pub should_quit: bool,
}

/// How long the animation on the Done screen lasts.
pub const CELEBRATION: Duration = Duration::from_secs(4);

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
            offset: 0,
            list_area: Rect::default(),
            page: 1,
            scroll: 0,
            show_help: false,
            status: None,
            job: None,
            clean_total: 0,
            scan_started: Instant::now(),
            dry_run,
            finished_at: None,
            done_summary: None,
            report_path: None,
            should_quit: false,
        }
    }

    /// Scrolls the results just enough to show the cursor in a list of `height` rows.
    pub fn scroll_to_cursor(&mut self, height: usize) {
        let lowest = (self.cursor + 1).saturating_sub(height);
        let last = self.rows.len().saturating_sub(height);
        self.offset = self.offset.clamp(lowest, self.cursor.max(lowest)).min(last);
    }

    /// Whether the current screen is moving and needs frequent redraws.
    pub fn is_animating(&self) -> bool {
        match self.screen {
            Screen::Scanning | Screen::Cleaning => true,
            Screen::Done => self.finished_at.is_some_and(|t| t.elapsed() < CELEBRATION),
            Screen::Results | Screen::Confirm => false,
        }
    }

    pub fn spinner_char(&self) -> char {
        let frame = self.scan_started.elapsed().as_millis() / 100;
        SPINNER[frame as usize % SPINNER.len()]
    }

    /// Message shown on the Results screen when the scan found nothing at all.
    pub fn empty_message(&self) -> &'static str {
        match self.mode {
            ScanMode::DownloadsDuplicatesOnly => "No duplicate files found in ~/Downloads.",
            ScanMode::Full => "No cleanup candidates found — your home directory is already clean!",
        }
    }

    pub fn scan_finished(&mut self, mut batches: Vec<Batch>) {
        // Biggest category first, and biggest batch first within each category.
        let mut totals: HashMap<Category, u64> = HashMap::new();
        for b in &batches {
            *totals.entry(b.category).or_default() += b.total_size();
        }
        batches.sort_by_cached_key(|b| {
            (
                Reverse(totals[&b.category]),
                b.category.title(),
                Reverse(b.total_size()),
            )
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
                let batch = &mut self.batches[idx];
                batch.selected = !batch.selected && batch.is_deletable();
                if !batch.is_deletable() {
                    self.status = Some("Can't be selected: .git is only reported");
                }
            }
            Some(Row::Header(cat)) => self.toggle_category(cat),
            None => {}
        }
    }

    /// Selects everything in a category, or clears it if everything is already selected.
    /// Irreplaceable batches are never selected this way, only one by one.
    fn toggle_category(&mut self, cat: Category) {
        let bulk = |b: &Batch| b.is_deletable() && !b.irreplaceable;
        let in_category = || self.batches.iter().filter(|b| b.category == cat);
        let select = in_category().any(|b| bulk(b) && !b.selected);
        let skipped = in_category().any(|b| !bulk(b) && !b.selected);
        if skipped && (select || in_category().all(|b| !b.selected)) {
            self.status = Some(if in_category().all(|b| !b.is_deletable()) {
                "Can't be selected: .git is only reported"
            } else {
                "Items marked ! must be selected one by one"
            });
        }
        for b in self.batches.iter_mut().filter(|b| b.category == cat) {
            b.selected = if select { b.selected || bulk(b) } else { false };
        }
    }

    fn category_at_cursor(&self) -> Option<Category> {
        self.current_row().map(|row| match row {
            Row::Header(cat) => cat,
            Row::Item(idx) => self.batches[idx].category,
        })
    }

    fn move_to_header(&mut self, cat: Category) {
        let header = |r: &Row| matches!(r, Row::Header(c) if *c == cat);
        if let Some(pos) = self.rows.iter().position(header) {
            self.cursor = pos;
        }
    }

    /// Folds or unfolds the category under the cursor, which ends up on its header.
    pub fn toggle_collapse_at_cursor(&mut self) {
        if let Some(cat) = self.category_at_cursor() {
            if !self.collapsed.remove(&cat) {
                self.collapsed.insert(cat);
            }
            self.rebuild_rows();
            self.move_to_header(cat);
        }
    }

    /// On an item, goes to its category header; on a header, folds the category.
    pub fn go_left(&mut self) {
        match self.current_row() {
            Some(Row::Item(idx)) => self.move_to_header(self.batches[idx].category),
            Some(Row::Header(cat)) if !self.collapsed.contains(&cat) => {
                self.toggle_collapse_at_cursor()
            }
            _ => {}
        }
    }

    /// Unfolds the category under the cursor.
    pub fn go_right(&mut self) {
        if let Some(Row::Header(cat)) = self.current_row() {
            if self.collapsed.contains(&cat) {
                self.toggle_collapse_at_cursor();
            }
        }
    }

    pub fn next_category(&mut self) {
        let is_header = |i: &usize| matches!(self.rows[*i], Row::Header(_));
        if let Some(pos) = (self.cursor + 1..self.rows.len()).find(is_header) {
            self.cursor = pos;
        }
    }

    pub fn previous_category(&mut self) {
        let is_header = |i: &usize| matches!(self.rows[*i], Row::Header(_));
        if let Some(pos) = (0..self.cursor).rev().find(is_header) {
            self.cursor = pos;
        }
    }

    /// Handles a click: the fold arrow and the checkbox act, the rest of the row just focuses it.
    pub fn click(&mut self, column: u16, row: u16) {
        if !self.list_area.contains((column, row).into()) {
            return;
        }
        let index = self.offset + usize::from(row - self.list_area.y);
        let Some(target) = self.rows.get(index).copied() else {
            return;
        };
        self.cursor = index;
        match (target, column - self.list_area.x) {
            (Row::Header(_), 0..=1) => self.toggle_collapse_at_cursor(),
            (_, 2..=5) => self.toggle_at_cursor(),
            _ => {}
        }
    }

    /// Scrolls the Confirm/Done text. Rendering clamps the lower end.
    pub fn scroll_by(&mut self, delta: i32) {
        self.scroll = self.scroll.saturating_add_signed(delta as isize);
    }

    pub fn open_confirm(&mut self) {
        if self.selected_count() == 0 {
            self.status = Some("Nothing selected yet: press Space to select");
        } else {
            self.scroll = 0;
            self.screen = Screen::Confirm;
        }
    }

    pub fn select_all_safe(&mut self) {
        for b in self.batches.iter_mut().filter(|b| b.is_low_risk()) {
            b.selected = true;
        }
    }

    pub fn clear_selection(&mut self) {
        for b in self.batches.iter_mut() {
            b.selected = false;
        }
    }

    /// Starts the cleanup on a background thread so the UI stays responsive.
    pub fn start_clean(&mut self) {
        let batches: Vec<Batch> = self
            .batches
            .iter()
            .filter(|b| b.selected)
            .cloned()
            .collect();
        self.clean_total = batches.iter().map(|b| b.items.len()).sum();

        let (tx, rx) = mpsc::channel();
        let started_items = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        self.job = Some(CleanJob {
            rx,
            started_items: started_items.clone(),
            stop: stop.clone(),
        });
        self.screen = Screen::Cleaning;

        let dry_run = self.dry_run;
        thread::spawn(move || {
            let result = cleaner::clean(&batches, dry_run, || {
                let proceed = !stop.load(Ordering::Relaxed);
                if proceed {
                    started_items.fetch_add(1, Ordering::Relaxed);
                }
                proceed
            });
            let _ = tx.send(result);
        });
    }

    /// Asks a running cleanup to stop after the item it is working on.
    pub fn stop_clean(&mut self) {
        if let Some(job) = &self.job {
            job.stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn poll_clean(&mut self) -> anyhow::Result<()> {
        let Some(job) = &self.job else { return Ok(()) };
        match job.rx.try_recv() {
            Ok(result) => self.clean_finished(result),
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                anyhow::bail!("the cleanup stopped unexpectedly; check the Trash for moved items")
            }
        }
        Ok(())
    }

    fn clean_finished(&mut self, result: CleanResult) {
        // A dry run moved nothing, so the list and the selection stay as they were.
        if !self.dry_run {
            let trashed: HashSet<&PathBuf> = result.trashed.iter().map(|t| &t.path).collect();
            for b in self.batches.iter_mut() {
                b.items.retain(|c| !trashed.contains(&c.path));
            }
            self.batches.retain(|b| !b.items.is_empty());
            self.rebuild_rows();
        }
        self.report_path = cleaner::write_report(&self.home, &result, self.dry_run).ok();
        self.done_summary = Some(result);
        self.finished_at = Some(Instant::now());
        self.job = None;
        self.scroll = 0;
        self.screen = Screen::Done;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Candidate, DevKind};

    fn batch(category: Category, name: &str) -> Batch {
        Batch {
            category,
            label: name.into(),
            items: vec![Candidate {
                path: PathBuf::from("/nonexistent").join(name),
                size: 10,
                is_dir: false,
                last_accessed: None,
            }],
            keep: None,
            selected: false,
            note: None,
            irreplaceable: false,
        }
    }

    fn app(batches: Vec<Batch>) -> App {
        let mut app = App::new(PathBuf::from("/nonexistent"), true, ScanMode::Full);
        app.scan_finished(batches);
        app
    }

    #[test]
    fn git_repos_cannot_be_selected() {
        let mut app = app(vec![batch(Category::DevClutter(DevKind::GitRepo), "git")]);
        app.toggle_at_cursor();
        app.move_cursor(1);
        app.toggle_at_cursor();
        assert_eq!(app.selected_count(), 0);
    }

    #[test]
    fn category_toggle_skips_irreplaceable_batches() {
        let mut backup = batch(Category::CacheLogs, "backup");
        backup.irreplaceable = true;
        let mut app = app(vec![batch(Category::CacheLogs, "cache"), backup]);
        app.toggle_at_cursor();
        assert_eq!(app.selected_count(), 1);
        assert!(!app.batches.iter().any(|b| b.selected && b.irreplaceable));

        // Once everything else is selected, toggling again clears the whole category.
        for b in app.batches.iter_mut() {
            b.selected = true;
        }
        app.toggle_at_cursor();
        assert_eq!(app.selected_count(), 0);
    }

    #[test]
    fn folding_from_an_item_lands_on_its_header() {
        let mut app = app(vec![
            batch(Category::CacheLogs, "a"),
            batch(Category::CacheLogs, "b"),
        ]);
        app.move_cursor(2);
        app.toggle_collapse_at_cursor();
        assert_eq!(app.cursor, 0);
        assert_eq!(app.rows.len(), 1);
        app.go_right();
        assert_eq!(app.rows.len(), 3);
    }

    #[test]
    fn biggest_category_comes_first() {
        let mut large = batch(Category::LargeOld, "large");
        large.items[0].size = 1000;
        let app = app(vec![batch(Category::CacheLogs, "cache"), large]);
        assert_eq!(app.batches[0].category, Category::LargeOld);
    }
}
