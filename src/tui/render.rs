use humansize::{format_size, BINARY};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Gauge, List, ListItem, Paragraph, Wrap};
use ratatui::Frame;

use crate::model::{Batch, Category};
use crate::util::days_since;

use super::app::{App, Row, Screen};

const DIM: Style = Style::new().fg(Color::DarkGray);
const WARN: Style = Style::new().fg(Color::Yellow);
const GOOD: Style = Style::new().fg(Color::Green);
const BAD: Style = Style::new().fg(Color::Red);

const HELP: &[(&str, &str)] = &[
    ("↑/↓  j/k", "move"),
    ("PgUp/PgDn", "move a page"),
    ("Home/End  g/G", "first / last row"),
    ("Tab/Shift+Tab", "next / previous category"),
    ("Space", "select item or whole category"),
    ("Enter", "fold / unfold category"),
    ("←/→  h/l", "fold / unfold, or go to header"),
    ("a", "select everything safe"),
    ("c", "clear selection"),
    ("d", "review and clean"),
    ("q  Ctrl+C", "quit"),
    ("Mouse", "wheel scrolls, click [ ] or ▼"),
    ("!", "marks items to check carefully"),
];

pub fn draw(frame: &mut Frame, app: &mut App) {
    match app.screen {
        Screen::Scanning => draw_scanning(frame, app),
        Screen::Results => draw_results(frame, app),
        Screen::Confirm => draw_confirm(frame, app),
        Screen::Cleaning => draw_cleaning(frame, app),
        Screen::Done => draw_done(frame, app),
    }
    if app.show_help {
        draw_help(frame);
    }
}

fn size(bytes: u64) -> String {
    format_size(bytes, BINARY)
}

fn title(app: &App, name: &str) -> Line<'static> {
    let mut spans = vec![Span::raw(format!(" mac-cleaner · {name} "))];
    if app.dry_run {
        spans.push(Span::styled("DRY RUN ", WARN.add_modifier(Modifier::BOLD)));
    }
    Line::from(spans)
}

/// A line of key hints. Put the most important first: a narrow terminal cuts off the end.
fn hints(keys: &[(&'static str, &'static str)]) -> Paragraph<'static> {
    let mut spans = Vec::new();
    for (key, action) in keys {
        spans.push(Span::styled(
            format!(" {key}"),
            Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::raw(format!(" {action} ")));
    }
    Paragraph::new(Line::from(spans))
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

/// Appends `text` to `lines`, breaking it at `width` columns so that long paths stay fully
/// readable. Continuation lines are indented by `indent` columns.
fn push_wrapped(
    lines: &mut Vec<Line<'static>>,
    text: &str,
    style: Style,
    indent: usize,
    width: usize,
) {
    // Always leave room for some text, however narrow the terminal is.
    let width = width.max(indent + 2);
    let mut current = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = Span::raw(c.to_string()).width();
        if used + w > width {
            lines.push(Line::styled(std::mem::take(&mut current), style));
            current = " ".repeat(indent);
            used = indent;
        }
        current.push(c);
        used += w;
    }
    lines.push(Line::styled(current, style));
}

/// Draws already wrapped lines at the app's scroll position, and clamps that position.
fn draw_scrollable(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    name: &str,
    lines: Vec<Line<'static>>,
) {
    let height = usize::from(area.height.saturating_sub(2));
    let max = lines.len().saturating_sub(height);
    app.page = height;
    app.scroll = app.scroll.min(max);

    let mut block = Block::bordered().title(title(app, name));
    if max > 0 {
        block = block.title_bottom(format!(
            " lines {}–{} of {} · ↑/↓ scroll ",
            app.scroll + 1,
            app.scroll + height,
            lines.len()
        ));
    }
    let visible: Vec<Line> = lines.into_iter().skip(app.scroll).take(height).collect();
    frame.render_widget(Paragraph::new(visible).block(block), area);
}

fn draw_scanning(frame: &mut Frame, app: &App) {
    let elapsed = app.scan_started.elapsed().as_secs();
    let text = vec![
        Line::from(format!(
            "{} Scanning your home directory… ({elapsed}s)",
            app.spinner_char()
        )),
        Line::styled("Nothing is changed until you confirm. q = quit", DIM),
    ];
    let p = Paragraph::new(text).block(Block::bordered().title(title(app, "Scanning")));
    frame.render_widget(p, centered(frame.area(), 60, 4));
}

fn draw_results(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let details_height = if area.height >= 16 { 6 } else { 0 };
    let [list_area, details_area, hint_area] = Layout::vertical([
        Constraint::Min(3),
        Constraint::Length(details_height),
        Constraint::Length(1),
    ])
    .areas(area);

    if app.rows.is_empty() {
        let body = Paragraph::new(app.empty_message())
            .wrap(Wrap { trim: true })
            .block(Block::bordered().title(title(app, "Results")));
        frame.render_widget(body, list_area);
        frame.render_widget(hints(&[("q", "quit")]), hint_area);
        return;
    }

    let summary = match app.status {
        Some(status) => Line::styled(format!(" {status} "), WARN),
        None if app.selected_count() == 0 => Line::styled(" nothing selected ", DIM),
        None => Line::styled(
            format!(
                " {} selected · {} ",
                app.selected_count(),
                size(app.selected_total())
            ),
            GOOD.add_modifier(Modifier::BOLD),
        ),
    };
    let position = format!(" {}/{} ", app.cursor + 1, app.rows.len());
    let block = Block::bordered()
        .title(title(app, "Results"))
        .title_bottom(summary)
        .title_bottom(Line::from(position).right_aligned());

    app.list_area = block.inner(list_area);
    app.page = usize::from(app.list_area.height);
    app.list_state.select(Some(app.cursor));

    let items: Vec<ListItem> = app
        .rows
        .iter()
        .map(|r| ListItem::new(row(app, *r)))
        .collect();
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
    frame.render_stateful_widget(list, list_area, &mut app.list_state);

    if details_height > 0 {
        draw_details(frame, details_area, app);
    }
    frame.render_widget(
        hints(&[
            ("Space", "select"),
            ("d", "clean"),
            ("q", "quit"),
            ("?", "help"),
            ("a", "all safe"),
            ("c", "clear"),
            ("Enter", "fold"),
        ]),
        hint_area,
    );
}

/// One row of the results list. `App::click` relies on the checkbox being in columns 2 to 5.
fn row(app: &App, row: Row) -> Line<'static> {
    match row {
        Row::Header(cat) => {
            let in_category = || app.batches.iter().filter(|b| b.category == cat);
            let total = in_category().count();
            let selected = in_category().filter(|b| b.selected).count();
            let arrow = if app.collapsed.contains(&cat) {
                "▶"
            } else {
                "▼"
            };
            let check = if !in_category().any(Batch::is_deletable) {
                " - "
            } else if selected == 0 {
                "[ ]"
            } else if selected == total {
                "[x]"
            } else {
                "[~]"
            };
            let count = if selected > 0 {
                format!("  {selected}/{total} selected")
            } else {
                format!("  {total} found")
            };
            Line::from(vec![
                Span::styled(
                    format!("{arrow} {check} {}  ", cat.title()),
                    Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    size(app.category_total(cat)),
                    Style::new().add_modifier(Modifier::BOLD),
                ),
                Span::styled(count, DIM),
            ])
        }
        Row::Item(idx) => {
            let b = &app.batches[idx];
            let (check, style) = match (b.is_deletable(), b.selected) {
                (false, _) => (" - ", DIM),
                (true, true) => ("[x]", GOOD),
                (true, false) => ("[ ]", Style::new()),
            };
            let mark = if b.irreplaceable { "!" } else { " " };
            Line::from(vec![
                Span::styled(format!("   {check}"), style),
                Span::styled(mark, WARN.add_modifier(Modifier::BOLD)),
                Span::styled(format!("{:>11}  {}", size(b.total_size()), name(b)), style),
            ])
        }
    }
}

/// The batch label without the prefix that repeats its category header.
fn name(b: &Batch) -> &str {
    match b.category {
        Category::DevClutter(kind) => b
            .label
            .strip_prefix(kind.label())
            .and_then(|rest| rest.strip_prefix(" — "))
            .unwrap_or(&b.label),
        _ => &b.label,
    }
}

/// Everything about the highlighted row that doesn't fit in the list.
fn draw_details(frame: &mut Frame, area: Rect, app: &App) {
    let width = usize::from(area.width.saturating_sub(2));
    let mut lines = Vec::new();
    match app.current_row() {
        Some(Row::Item(idx)) => {
            let b = &app.batches[idx];
            if let Some(note) = &b.note {
                let style = if b.irreplaceable { WARN } else { Style::new() };
                push_wrapped(&mut lines, note, style, 0, width);
            }
            if let Some(keep) = &b.keep {
                let text = format!("keep:   {}", keep.display());
                push_wrapped(&mut lines, &text, GOOD, 8, width);
                for item in &b.items {
                    let text = format!("remove: {}", item.path.display());
                    push_wrapped(&mut lines, &text, BAD, 8, width);
                }
            } else if let Some(item) = b.items.first() {
                let path = item.path.display().to_string();
                push_wrapped(&mut lines, &path, Style::new(), 2, width);
                let kind = if item.is_dir { "Folder" } else { "File" };
                let accessed = match item.last_accessed.map(days_since) {
                    Some(0) => ", last accessed today".to_string(),
                    Some(1) => ", last accessed yesterday".to_string(),
                    Some(days) => format!(", last accessed {days} days ago"),
                    None => String::new(),
                };
                lines.push(Line::styled(format!("{kind}{accessed}"), DIM));
            }
        }
        Some(Row::Header(cat)) => {
            lines.push(Line::from(about(cat)));
        }
        None => {}
    }
    let height = usize::from(area.height.saturating_sub(2));
    if lines.len() > height {
        lines.truncate(height.saturating_sub(1));
        lines.push(Line::styled("… full list on the confirmation screen", DIM));
    }
    let details = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(Block::bordered().border_style(DIM).title(" Details "));
    frame.render_widget(details, area);
}

fn about(cat: Category) -> &'static str {
    match cat {
        Category::CacheLogs => {
            "Apps recreate caches and logs as needed. Items marked ! can't be recreated and must \
             be selected one by one."
        }
        Category::DevClutter(_) if !cat.is_low_risk() => {
            "Shown for information only. Run `git gc` in a repository to shrink it."
        }
        Category::DevClutter(_) => {
            "Build output and dependencies. Rebuild or reinstall to restore."
        }
        Category::LargeOld => "Your biggest files. Check each one before selecting it.",
        Category::Duplicates => {
            "Files with identical content. The oldest copy is kept, the others are removed."
        }
    }
}

/// The full list of what a cleanup will do. Duplicates show the *full* path of the file being kept
/// and of every file being removed: an abbreviated label isn't enough when confirming a delete.
fn confirm_lines(app: &App, width: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for b in app.batches.iter().filter(|b| b.selected) {
        let heading = if b.category == Category::Duplicates {
            format!(
                "{:>11}  {} duplicate(s)",
                size(b.total_size()),
                b.items.len()
            )
        } else {
            format!("{:>11}  {}", size(b.total_size()), b.label)
        };
        push_wrapped(&mut lines, &heading, Style::new(), 13, width);
        if let Some(keep) = &b.keep {
            let text = format!("    keep:   {}", keep.display());
            push_wrapped(&mut lines, &text, GOOD, 12, width);
            for item in &b.items {
                let text = format!("    remove: {}", item.path.display());
                push_wrapped(&mut lines, &text, BAD, 12, width);
            }
        }
        if let (true, Some(note)) = (b.irreplaceable, &b.note) {
            push_wrapped(&mut lines, &format!("           ! {note}"), WARN, 13, width);
        }
    }
    lines
}

fn draw_confirm(frame: &mut Frame, app: &mut App) {
    let [body_area, prompt_area, hint_area] = Layout::vertical([
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    let lines = confirm_lines(app, usize::from(body_area.width.saturating_sub(2)));
    draw_scrollable(frame, body_area, app, "Confirm cleanup", lines);

    let prompt = format!(
        " Move {} selected item(s) ({}) to the Trash?",
        app.selected_count(),
        size(app.selected_total())
    );
    frame.render_widget(
        Paragraph::new(prompt).style(Style::new().add_modifier(Modifier::BOLD)),
        prompt_area,
    );
    let yes = if app.dry_run {
        "yes (dry run, nothing is moved)"
    } else {
        "yes, move to Trash"
    };
    frame.render_widget(hints(&[("y", yes), ("n/Esc", "back")]), hint_area);
}

fn draw_cleaning(frame: &mut Frame, app: &App) {
    let Some(job) = &app.job else { return };
    let total = app.clean_total.max(1);
    let done = job.progress().min(total);

    let area = centered(frame.area(), 60, 5);
    let block = Block::bordered().title(title(app, "Cleaning"));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [text_area, gauge_area, hint_area] =
        Layout::vertical([Constraint::Length(1); 3]).areas(inner);

    let text = if job.is_stopping() {
        "Stopping after the current item…"
    } else {
        "Moving items to the Trash…"
    };
    frame.render_widget(
        Paragraph::new(format!("{} {text}", app.spinner_char())),
        text_area,
    );
    let gauge = Gauge::default()
        .gauge_style(Style::new().fg(Color::Cyan))
        .ratio(done as f64 / total as f64)
        .label(format!("{done}/{total}"));
    frame.render_widget(gauge, gauge_area);
    frame.render_widget(hints(&[("Esc", "stop")]), hint_area);
}

fn draw_done(frame: &mut Frame, app: &mut App) {
    let [body_area, hint_area] =
        Layout::vertical([Constraint::Min(3), Constraint::Length(1)]).areas(frame.area());
    let width = usize::from(body_area.width.saturating_sub(2));

    let mut lines = Vec::new();
    if let Some(summary) = &app.done_summary {
        let verb = if app.dry_run { "Would move" } else { "Moved" };
        let text = format!(
            "{verb} {} item(s) ({}) to the Trash.",
            summary.trashed.len(),
            size(summary.bytes_trashed)
        );
        push_wrapped(&mut lines, &text, GOOD, 0, width);
        if !app.dry_run && !summary.trashed.is_empty() {
            let text = "Empty the Trash in Finder to free the space.";
            push_wrapped(&mut lines, text, Style::new(), 0, width);
        }
        let left = app.clean_total - summary.trashed.len() - summary.failed.len();
        if left > 0 {
            let text = format!("Stopped early: {left} item(s) were left untouched.");
            push_wrapped(&mut lines, &text, WARN, 0, width);
        }
        if let Some(path) = &app.report_path {
            lines.push(Line::default());
            push_wrapped(
                &mut lines,
                &format!("Report: {}", path.display()),
                DIM,
                8,
                width,
            );
        }
        if !summary.failed.is_empty() {
            lines.push(Line::default());
            let text = format!("{} item(s) not moved:", summary.failed.len());
            push_wrapped(&mut lines, &text, BAD, 0, width);
            for (path, err) in &summary.failed {
                let text = format!("  {}", path.display());
                push_wrapped(&mut lines, &text, Style::new(), 4, width);
                push_wrapped(&mut lines, &format!("    {err}"), DIM, 4, width);
            }
        }
    }
    draw_scrollable(frame, body_area, app, "Done", lines);
    frame.render_widget(
        hints(&[("b", "back to results"), ("r", "rescan"), ("q", "quit")]),
        hint_area,
    );
}

fn draw_help(frame: &mut Frame) {
    let lines: Vec<Line> = HELP
        .iter()
        .map(|(key, action)| {
            Line::from(vec![
                Span::styled(format!(" {key:<15}"), Style::new().fg(Color::Cyan)),
                Span::raw(*action),
            ])
        })
        .collect();
    let area = centered(frame.area(), 52, HELP.len() as u16 + 2);
    let block = Block::bordered()
        .title(" Keys ")
        .title_bottom(" any key closes ");
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Candidate;
    use crate::tui::ScanMode;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use std::path::PathBuf;

    fn screen(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| draw(f, app)).unwrap();
        terminal.backend().to_string()
    }

    fn app_with_duplicates(copies: usize) -> App {
        let items = (0..copies)
            .map(|i| Candidate {
                path: PathBuf::from(format!("/home/copy-{i}")),
                size: 10,
                is_dir: false,
                last_accessed: None,
            })
            .collect();
        let mut app = App::new(PathBuf::from("/home"), true, ScanMode::Full);
        app.scan_finished(vec![Batch {
            category: Category::Duplicates,
            label: "copies".into(),
            items,
            keep: Some(PathBuf::from("/home/original")),
            selected: true,
            note: None,
            irreplaceable: false,
        }]);
        app
    }

    #[test]
    fn main_keys_are_visible_in_a_standard_terminal() {
        let out = screen(&mut app_with_duplicates(1), 80, 24);
        for hint in ["Space select", "d clean", "q quit", "? help", "Enter fold"] {
            assert!(out.contains(hint), "missing {hint:?} in\n{out}");
        }
    }

    #[test]
    fn confirm_can_scroll_to_every_path() {
        let mut app = app_with_duplicates(60);
        app.open_confirm();
        let top = screen(&mut app, 80, 24);
        assert!(top.contains("/home/original") && !top.contains("/home/copy-59"));
        assert!(top.contains("to the Trash?"));

        app.scroll_by(1_000_000);
        let bottom = screen(&mut app, 80, 24);
        assert!(bottom.contains("/home/copy-59"));
        assert!(bottom.contains("to the Trash?"));
    }

    #[test]
    fn long_text_is_wrapped_without_losing_any() {
        let mut lines = Vec::new();
        push_wrapped(&mut lines, "abcdefghij", Style::new(), 2, 6);
        let text: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        assert_eq!(text, ["abcdef", "  ghij"]);
    }

    #[test]
    fn every_screen_survives_a_tiny_terminal() {
        let mut app = app_with_duplicates(3);
        for (width, height) in [(1, 1), (10, 3), (20, 8)] {
            app.show_help = true;
            app.screen = Screen::Results;
            screen(&mut app, width, height);
            app.show_help = false;
            app.open_confirm();
            screen(&mut app, width, height);
            app.screen = Screen::Done;
            screen(&mut app, width, height);
        }
    }
}
