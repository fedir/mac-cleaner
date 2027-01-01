mod app;
mod art;
mod render;
mod theme;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyModifiers,
    MouseButton, MouseEvent, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use crate::model::Batch;
use crate::scan;
use crate::util::DIRS_LISTED;

use app::{App, Screen};

/// Which scanners a run should use. `DownloadsDuplicatesOnly` is the standalone mode that
/// skips caches/dev-clutter/large-files entirely and only looks for duplicates inside
/// `~/Downloads` — useful when all you want is a quick pass over that one folder.
#[derive(Clone, Copy)]
pub enum ScanMode {
    Full,
    DownloadsDuplicatesOnly,
}

pub fn run_scan(home: &Path, mode: ScanMode) -> Vec<Batch> {
    match mode {
        ScanMode::Full => scan::scan_all(home),
        ScanMode::DownloadsDuplicatesOnly => scan::scan_downloads_duplicates(home),
    }
}

fn spawn_scan(home: PathBuf, mode: ScanMode) -> mpsc::Receiver<Vec<Batch>> {
    DIRS_LISTED.store(0, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let batches = run_scan(&home, mode);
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
            match rx.try_recv() {
                Ok(batches) => app.scan_finished(batches),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    anyhow::bail!("the scan stopped unexpectedly")
                }
            }
        }
        app.poll_clean()?;

        terminal.draw(|f| render::draw(f, &mut app))?;

        // Handle everything that is queued before redrawing: mouse capture reports every movement.
        let mut wait = Duration::from_millis(if app.is_animating() { 40 } else { 100 });
        while !app.should_quit && event::poll(wait)? {
            match event::read()? {
                Event::Key(key) => handle_key(&mut app, key, home, mode, &mut rx),
                Event::Mouse(mouse) => handle_mouse(&mut app, mouse),
                _ => {}
            }
            wait = Duration::ZERO;
        }

        if app.should_quit {
            break;
        }
    }
    Ok(())
}

fn handle_mouse(app: &mut App, mouse: MouseEvent) {
    let delta = match mouse.kind {
        MouseEventKind::ScrollUp => -3,
        MouseEventKind::ScrollDown => 3,
        MouseEventKind::Down(MouseButton::Left) => {
            if matches!(app.screen, Screen::Results) && !app.show_help {
                app.status = None;
                app.click(mouse.column, mouse.row);
            }
            return;
        }
        _ => return,
    };
    match app.screen {
        Screen::Results if !app.show_help => app.move_cursor(delta),
        Screen::Confirm | Screen::Done => app.scroll_by(delta),
        _ => {}
    }
}

/// Maps the navigation keys shared by all scrolling screens to a number of rows.
fn scroll_delta(key: KeyCode, page: usize) -> Option<i32> {
    // Far enough to reach either end, without overflowing when added to a position.
    const END: i32 = 1_000_000;
    let page = page.saturating_sub(1).max(1) as i32;
    match key {
        KeyCode::Up | KeyCode::Char('k') => Some(-1),
        KeyCode::Down | KeyCode::Char('j') => Some(1),
        KeyCode::PageUp => Some(-page),
        KeyCode::PageDown => Some(page),
        KeyCode::Home | KeyCode::Char('g') => Some(-END),
        KeyCode::End | KeyCode::Char('G') => Some(END),
        _ => None,
    }
}

fn handle_key(
    app: &mut App,
    key: KeyEvent,
    home: &Path,
    mode: ScanMode,
    rx: &mut mpsc::Receiver<Vec<Batch>>,
) {
    // Raw mode turns Ctrl+C into an ordinary key press.
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let interrupt = ctrl && key.code == KeyCode::Char('c');
    if ctrl && !interrupt {
        return;
    }
    app.status = None;

    if let Screen::Cleaning = app.screen {
        // Quitting here would lose the report, so finish the current item first.
        if interrupt || key.code == KeyCode::Esc {
            app.stop_clean();
        }
        return;
    }
    if interrupt {
        app.should_quit = true;
        return;
    }
    if app.show_help {
        app.show_help = false;
        return;
    }

    let delta = scroll_delta(key.code, app.page);
    match app.screen {
        Screen::Scanning => {
            if key.code == KeyCode::Char('q') {
                app.should_quit = true;
            }
        }
        Screen::Results => match key.code {
            KeyCode::Char('q') => app.should_quit = true,
            KeyCode::Char('?') => app.show_help = true,
            KeyCode::Char(' ') => app.toggle_at_cursor(),
            KeyCode::Enter => app.toggle_collapse_at_cursor(),
            KeyCode::Left | KeyCode::Char('h') => app.go_left(),
            KeyCode::Right | KeyCode::Char('l') => app.go_right(),
            KeyCode::Tab => app.next_category(),
            KeyCode::BackTab => app.previous_category(),
            KeyCode::Char('a') => app.select_all_safe(),
            KeyCode::Char('c') => app.clear_selection(),
            KeyCode::Char('d') => app.open_confirm(),
            _ => {
                if let Some(delta) = delta {
                    app.move_cursor(delta);
                }
            }
        },
        Screen::Confirm => match key.code {
            KeyCode::Char('y') => app.start_clean(),
            KeyCode::Char('n') | KeyCode::Esc => app.screen = Screen::Results,
            _ => app.scroll_by(delta.unwrap_or(0)),
        },
        Screen::Cleaning => {}
        Screen::Done => match key.code {
            KeyCode::Char('q') => app.should_quit = true,
            KeyCode::Char('b') | KeyCode::Esc => app.screen = Screen::Results,
            KeyCode::Char('r') => {
                *rx = spawn_scan(home.to_path_buf(), mode);
                *app = App::new(home.to_path_buf(), app.dry_run, mode);
            }
            _ => app.scroll_by(delta.unwrap_or(0)),
        },
    }
}
