mod app;
mod render;

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use crate::model::Batch;
use crate::scan;

use app::{App, Screen};

/// Which scanners a run should use. `DownloadsDuplicatesOnly` is the standalone mode that
/// skips caches/dev-clutter/large-files entirely and only looks for duplicates inside
/// `~/Downloads` — useful when all you want is a quick pass over that one folder.
#[derive(Clone, Copy)]
pub enum ScanMode {
    Full,
    DownloadsDuplicatesOnly,
}

fn run_scan(home: PathBuf, mode: ScanMode) -> Vec<Batch> {
    match mode {
        ScanMode::Full => {
            let mut batches: Vec<Batch> = Vec::new();
            batches.extend(scan::scan_cache_logs(&home));
            batches.extend(scan::scan_dev_clutter(&home));

            let claimed: HashSet<PathBuf> = batches
                .iter()
                .flat_map(|b| b.items.iter().map(|c| c.path.clone()))
                .collect();
            batches.extend(scan::scan_large_files(&home, &claimed));
            batches.extend(scan::scan_duplicates(&home));
            batches
        }
        ScanMode::DownloadsDuplicatesOnly => scan::scan_downloads_duplicates(&home),
    }
}

fn spawn_scan(home: PathBuf, mode: ScanMode) -> mpsc::Receiver<Vec<Batch>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let batches = run_scan(home, mode);
        let _ = tx.send(batches);
    });
    rx
}

pub fn run(home: &Path, dry_run: bool, mode: ScanMode) -> anyhow::Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let result = run_app(&mut terminal, home, dry_run, mode);

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;

    result
}

fn run_app<B: ratatui::backend::Backend>(
    terminal: &mut Terminal<B>,
    home: &Path,
    dry_run: bool,
    mode: ScanMode,
) -> anyhow::Result<()> {
    let mut app = App::new(home.to_path_buf(), dry_run, mode);
    let mut rx = spawn_scan(home.to_path_buf(), mode);

    loop {
        if let Screen::Scanning = app.screen {
            if let Ok(batches) = rx.try_recv() {
                app.scan_finished(batches);
            }
        }

        terminal.draw(|f| render::draw(f, &app))?;

        if event::poll(Duration::from_millis(100))? {
            if let Event::Key(key) = event::read()? {
                handle_key(&mut app, key.code, home, mode, &mut rx);
            }
        } else {
            app.tick();
        }

        if app.should_quit {
            break;
        }
    }
    Ok(())
}

fn handle_key(
    app: &mut App,
    key: KeyCode,
    home: &Path,
    mode: ScanMode,
    rx: &mut mpsc::Receiver<Vec<Batch>>,
) {
    match app.screen {
        Screen::Scanning => {
            if key == KeyCode::Char('q') {
                app.should_quit = true;
            }
        }
        Screen::Results => match key {
            KeyCode::Char('q') => app.should_quit = true,
            KeyCode::Up | KeyCode::Char('k') => app.move_cursor(-1),
            KeyCode::Down | KeyCode::Char('j') => app.move_cursor(1),
            KeyCode::Char(' ') => app.toggle_at_cursor(),
            KeyCode::Enter => app.toggle_collapse_at_cursor(),
            KeyCode::Char('a') => app.select_all_safe(),
            KeyCode::Char('c') => app.clear_selection(),
            KeyCode::Char('d') => {
                if app.selected_count() > 0 {
                    app.screen = Screen::Confirm;
                }
            }
            _ => {}
        },
        Screen::Confirm => match key {
            KeyCode::Char('y') => app.run_clean(),
            KeyCode::Char('n') | KeyCode::Esc => app.screen = Screen::Results,
            _ => {}
        },
        Screen::Done => match key {
            KeyCode::Char('q') => app.should_quit = true,
            KeyCode::Char('r') => {
                *rx = spawn_scan(home.to_path_buf(), mode);
                *app = App::new(home.to_path_buf(), app.dry_run, mode);
            }
            _ => {}
        },
    }
}
