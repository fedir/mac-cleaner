use std::sync::atomic::Ordering;
use std::time::Duration;

use humansize::{format_size, BINARY};
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Clear, Padding, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState,
    Wrap,
};
use ratatui::Frame;

use crate::model::{Batch, Category, DevKind};
use crate::util::{days_since, DIRS_LISTED};

use super::app::{App, Row, Screen, CELEBRATION};
use super::art;
use super::theme::{self, bad, dim, good, warn};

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
    ("Mouse", "wheel scrolls, click ○ or ▼"),
    ("!", "marks items to check carefully"),
];

pub fn draw(frame: &mut Frame, app: &mut App) {
    frame.render_widget(Block::new().style(theme::base()), frame.area());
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

fn bold(style: Style) -> Style {
    style.add_modifier(Modifier::BOLD)
}

fn panel() -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::border())
}

/// The top line of every screen: app name, screen name, and a note on the right.
fn draw_header(frame: &mut Frame, area: Rect, app: &App, name: &str, right: Line<'static>) {
    let mut spans = vec![Span::raw(" ")];
    spans.extend(theme::gradient_spans("✦ mac-cleaner", 13, 0.0));
    spans.push(Span::styled(format!("  {name}  "), dim()));
    if app.dry_run {
        spans.push(Span::styled(" DRY RUN ", theme::badge()));
    }
    let left = Line::from(spans);
    if left.width() + right.width() < usize::from(area.width) {
        frame.render_widget(right.right_aligned(), area);
        // Only as wide as its text, so that it doesn't reset the note.
        let width = left.width() as u16;
        frame.render_widget(left, Rect { width, ..area });
    } else {
        frame.render_widget(left, area);
    }
}

/// A line of key hints. Put the most important first: a narrow terminal cuts off the end.
fn hints(keys: &[(&'static str, &'static str)]) -> Paragraph<'static> {
    let mut spans = Vec::new();
    for (key, action) in keys {
        spans.push(Span::styled(format!(" {key} "), theme::key()));
        spans.push(Span::raw(format!(" {action} ")));
    }
    Paragraph::new(Line::from(spans))
}

/// A horizontal bar of up to `width` columns, precise to an eighth of a column.
fn bar(ratio: f64, width: usize) -> String {
    const PARTS: [&str; 8] = ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];
    let eighths = (ratio.clamp(0.0, 1.0) * width as f64 * 8.0).round() as usize;
    "█".repeat(eighths / 8) + PARTS[eighths % 8]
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

    let mut block = panel().title(Span::styled(format!(" {name} "), bold(theme::text())));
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
    let area = frame.area();
    let elapsed = app.scan_started.elapsed();
    let phase = -elapsed.as_secs_f32() * 0.35;

    let mut lines: Vec<Line> = Vec::new();
    if area.width >= 62 && area.height >= 19 {
        for word in ["MAC", "CLEANER"] {
            for (i, row) in art::logo(word).iter().enumerate() {
                // Shifting each row makes the gradient run diagonally.
                lines.push(Line::from(theme::gradient_spans(
                    row,
                    58,
                    phase + i as f32 * 0.03,
                )));
            }
        }
    } else {
        lines.push(Line::from(theme::gradient_spans(
            "✦ mac-cleaner ✦",
            15,
            phase,
        )));
    }
    lines.push(Line::default());

    // The total is unknown, so a light sweeps along the track instead of filling it.
    let track = 44;
    let center = (elapsed.as_secs_f32() * 0.8).sin() * 0.5 + 0.5;
    let sweep = (0..track).map(|i| {
        let position = i as f32 / track as f32;
        if (position - center).abs() < 0.14 {
            Span::styled(
                "━",
                Style::new().fg(theme::gradient(position * 0.75 + phase)),
            )
        } else {
            Span::styled("─", theme::border())
        }
    });
    lines.push(Line::from_iter(sweep));
    lines.push(Line::from(vec![
        Span::raw(format!("{} ", app.spinner_char())),
        Span::styled(
            thousands(DIRS_LISTED.load(Ordering::Relaxed)),
            bold(theme::text()),
        ),
        Span::raw(format!(" folders explored · {}s", elapsed.as_secs())),
    ]));
    lines.push(Line::styled(
        "Nothing is changed until you confirm · q to quit",
        dim(),
    ));

    let height = lines.len() as u16;
    frame.render_widget(
        Paragraph::new(lines).centered(),
        centered(area, area.width, height),
    );
}

/// Formats a count with separators, e.g. `12,345`.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Shows how the space splits up between categories: a stacked bar with a legend below.
fn draw_overview(frame: &mut Frame, area: Rect, app: &App) {
    let mut totals: Vec<(Category, u64)> = Vec::new();
    for b in &app.batches {
        // Batches are grouped by category.
        match totals.last_mut() {
            Some((cat, total)) if *cat == b.category => *total += b.total_size(),
            _ => totals.push((b.category, b.total_size())),
        }
    }
    let all: u64 = totals.iter().map(|(_, size)| size).sum();
    let width = usize::from(area.width.saturating_sub(2));

    let mut segments = vec![Span::raw(" ")];
    let mut legend = Line::default();
    let (mut sum, mut drawn) = (0, 0);
    for (cat, total) in totals {
        let style = Style::new().fg(theme::category(cat));
        sum += total;
        let end = (sum as f64 / all.max(1) as f64 * width as f64).round() as usize;
        segments.push(Span::styled("█".repeat(end.saturating_sub(drawn)), style));
        drawn = end;

        let text = format!(" {} {}", short_title(cat), size(total));
        // Biggest first, so whatever doesn't fit matters least.
        if legend.width() + text.chars().count() + 2 <= width {
            legend.push_span(Span::styled(" ●", style));
            legend.push_span(Span::styled(text, dim()));
        }
    }
    frame.render_widget(Paragraph::new(vec![Line::from(segments), legend]), area);
}

fn short_title(cat: Category) -> &'static str {
    match cat {
        Category::CacheLogs => "Caches",
        Category::LargeOld => "Large",
        Category::Duplicates => "Duplicates",
        Category::DevClutter(kind) => match kind {
            DevKind::NodeModules => "node_modules",
            DevKind::RustTarget => "Rust",
            DevKind::BuildDir => "Builds",
            DevKind::PythonEnv => "Python",
            DevKind::GitRepo => ".git",
        },
    }
}

fn draw_results(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let tall = area.height >= 20 && !app.rows.is_empty();
    let [header_area, overview_area, list_area, details_area, hint_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(if tall { 2 } else { 0 }),
        Constraint::Min(3),
        Constraint::Length(if area.height >= 16 { 6 } else { 0 }),
        Constraint::Length(1),
    ])
    .areas(area);

    if app.rows.is_empty() {
        draw_header(frame, header_area, app, "Results", Line::default());
        let body = Paragraph::new(vec![
            Line::from(theme::gradient_spans("✦ ✦ ✦", 5, 0.0)),
            Line::styled(app.empty_message(), bold(good())),
        ])
        .wrap(Wrap { trim: true })
        .centered();
        let space = list_area.union(details_area);
        frame.render_widget(body, centered(space, space.width, 4));
        frame.render_widget(hints(&[("q", "quit")]), hint_area);
        return;
    }

    let found: u64 = app.batches.iter().map(Batch::total_size).sum();
    let found = Line::from(vec![
        Span::styled(size(found), bold(theme::text())),
        Span::styled(" found ", dim()),
    ]);
    draw_header(frame, header_area, app, "Results", found);
    if tall {
        draw_overview(frame, overview_area, app);
    }

    let summary = match app.status {
        Some(status) => Line::styled(format!(" {status} "), warn()),
        None if app.selected_count() == 0 => Line::styled(" nothing selected ", dim()),
        None => Line::styled(
            format!(
                " ✔ {} selected · {} ",
                app.selected_count(),
                size(app.selected_total())
            ),
            bold(good()),
        ),
    };
    let position = format!(" {}/{} ", app.cursor + 1, app.rows.len());
    let block = panel()
        .title_bottom(summary)
        .title_bottom(Line::styled(position, dim()).right_aligned());

    app.list_area = block.inner(list_area);
    let height = usize::from(app.list_area.height);
    app.page = height;
    app.scroll_to_cursor(height);

    // Only the visible rows are built: a scan can find many thousands.
    let width = usize::from(app.list_area.width);
    let rows: Vec<Line> = (app.offset..app.rows.len())
        .take(height)
        .map(|i| {
            let mut line = row(app, app.rows[i], i == app.cursor, width);
            if i == app.cursor {
                let padding = width.saturating_sub(line.width());
                line.push_span(" ".repeat(padding));
                line = line.style(theme::cursor());
            }
            line
        })
        .collect();
    frame.render_widget(Paragraph::new(rows).block(block), list_area);

    if app.rows.len() > height && height > 2 {
        let mut state = ScrollbarState::new(app.rows.len() - height).position(app.offset);
        let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(None)
            .end_symbol(None)
            .track_symbol(Some("│"))
            .track_style(theme::border())
            .thumb_symbol("┃")
            .thumb_style(Style::new().fg(theme::gradient(0.25)));
        let area = list_area.inner(Margin::new(0, 1));
        frame.render_stateful_widget(scrollbar, area, &mut state);
    }

    if details_area.height > 0 {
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

/// One row of the results list. `App::click` relies on the fold arrow being in column 1 and the
/// checkbox in columns 3 to 5.
fn row(app: &App, row: Row, is_cursor: bool, width: usize) -> Line<'static> {
    let cat = row_category(app, row);
    let accent = Style::new().fg(theme::category(cat));
    // Also marks the cursor where colors are turned off.
    let marker = Span::styled(if is_cursor { "▌" } else { " " }, accent);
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
                " ○ "
            } else if selected == total {
                " ● "
            } else {
                " ◐ "
            };
            let count = if selected > 0 {
                format!("  {selected}/{total} selected")
            } else {
                format!("  {total} found")
            };
            Line::from(vec![
                marker,
                Span::styled(format!("{arrow} {check} {}  ", cat.title()), bold(accent)),
                Span::styled(size(app.category_total(cat)), bold(theme::text())),
                Span::styled(count, dim()),
            ])
        }
        Row::Item(idx) => {
            let b = &app.batches[idx];
            let (check, style) = match (b.is_deletable(), b.selected) {
                (false, _) => (" - ", dim()),
                (true, true) => (" ● ", good()),
                (true, false) => (" ○ ", Style::new()),
            };
            let mark = if b.irreplaceable { "!" } else { " " };
            let mut spans = vec![
                marker,
                Span::styled(format!("  {check}"), style),
                Span::styled(mark, bold(warn())),
                Span::styled(format!("{:>11} ", size(b.total_size())), style),
            ];
            if width >= 70 {
                // Compared with the biggest in its category, which comes first.
                let biggest = app.batches.iter().find(|o| o.category == cat);
                let biggest = biggest.map_or(1, |o| o.total_size().max(1));
                let bar = bar(b.total_size() as f64 / biggest as f64, 8);
                spans.push(Span::styled(format!("{bar:<8} "), accent));
            }
            spans.push(Span::styled(format!(" {}", name(b)), style));
            Line::from(spans)
        }
    }
}

fn row_category(app: &App, row: Row) -> Category {
    match row {
        Row::Header(cat) => cat,
        Row::Item(idx) => app.batches[idx].category,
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
                let style = if b.irreplaceable {
                    warn()
                } else {
                    Style::new()
                };
                push_wrapped(&mut lines, note, style, 0, width);
            }
            if let Some(keep) = &b.keep {
                let text = format!("keep:   {}", keep.display());
                push_wrapped(&mut lines, &text, good(), 8, width);
                for item in &b.items {
                    let text = format!("remove: {}", item.path.display());
                    push_wrapped(&mut lines, &text, bad(), 8, width);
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
                lines.push(Line::styled(format!("{kind}{accessed}"), dim()));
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
        lines.push(Line::styled(
            "… full list on the confirmation screen",
            dim(),
        ));
    }
    let details = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(panel().title(Span::styled(" Details ", dim())));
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
            push_wrapped(&mut lines, &text, good(), 12, width);
            for item in &b.items {
                let text = format!("    remove: {}", item.path.display());
                push_wrapped(&mut lines, &text, bad(), 12, width);
            }
        }
        if let (true, Some(note)) = (b.irreplaceable, &b.note) {
            push_wrapped(
                &mut lines,
                &format!("           ! {note}"),
                warn(),
                13,
                width,
            );
        }
    }
    lines
}

fn draw_confirm(frame: &mut Frame, app: &mut App) {
    let [header_area, body_area, prompt_area, hint_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    draw_header(frame, header_area, app, "Confirm", Line::default());
    let lines = confirm_lines(app, usize::from(body_area.width.saturating_sub(2)));
    draw_scrollable(frame, body_area, app, "Ready to clean", lines);

    let prompt = Line::from(vec![
        Span::raw(format!(" Move {} selected item(s) (", app.selected_count())),
        Span::styled(size(app.selected_total()), good()),
        Span::raw(") to the Trash?"),
    ]);
    frame.render_widget(prompt.style(bold(theme::text())), prompt_area);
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
    let ratio = done as f64 / total as f64;
    let phase = -app.scan_started.elapsed().as_secs_f32() * 0.5;

    let [header_area, body_area] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(frame.area());
    draw_header(frame, header_area, app, "Cleaning", Line::default());

    let area = centered(body_area, 64, 7);
    let width = usize::from(area.width.saturating_sub(4));
    let filled = bar(ratio, width);
    let rest = width.saturating_sub(filled.chars().count());
    let mut gauge = theme::gradient_spans(&filled, width, phase);
    gauge.push(Span::styled("░".repeat(rest), theme::border()));

    let text = if job.is_stopping() {
        "Stopping after the current item…"
    } else {
        "Moving items to the Trash…"
    };
    let lines = vec![
        Line::from(format!("{} {text}", app.spinner_char())),
        Line::default(),
        Line::from(gauge),
        Line::from(vec![
            Span::styled(format!("{:.0}%", ratio * 100.0), bold(theme::text())),
            Span::styled(format!("  {done}/{total} · Esc to stop"), dim()),
        ]),
    ];
    let block = panel().padding(Padding::new(1, 1, 1, 0));
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

fn draw_done(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let hero = area.height >= 18 && area.width >= 50;
    let [header_area, hero_area, body_area, hint_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(if hero { 6 } else { 0 }),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(area);
    draw_header(frame, header_area, app, "Done", Line::default());
    let width = usize::from(body_area.width.saturating_sub(2));
    let elapsed = app.finished_at.map_or(CELEBRATION, |t| t.elapsed());

    let mut lines = Vec::new();
    let mut celebrate = false;
    if let Some(summary) = &app.done_summary {
        celebrate = !app.dry_run && !summary.trashed.is_empty();
        if hero {
            draw_hero(
                frame,
                hero_area,
                summary.bytes_trashed,
                app.dry_run,
                elapsed,
            );
        }
        let verb = if app.dry_run { "Would move" } else { "Moved" };
        let text = format!(
            "{verb} {} item(s) ({}) to the Trash.",
            summary.trashed.len(),
            size(summary.bytes_trashed)
        );
        push_wrapped(&mut lines, &text, good(), 0, width);
        if celebrate {
            let text = "Empty the Trash in Finder to free the space.";
            push_wrapped(&mut lines, text, Style::new(), 0, width);
        }
        let left = app.clean_total - summary.trashed.len() - summary.failed.len();
        if left > 0 {
            let text = format!("Stopped early: {left} item(s) were left untouched.");
            push_wrapped(&mut lines, &text, warn(), 0, width);
        }
        if let Some(path) = &app.report_path {
            lines.push(Line::default());
            let text = format!("Report: {}", path.display());
            push_wrapped(&mut lines, &text, dim(), 8, width);
        }
        if !summary.failed.is_empty() {
            lines.push(Line::default());
            let text = format!("{} item(s) not moved:", summary.failed.len());
            push_wrapped(&mut lines, &text, bad(), 0, width);
            for (path, err) in &summary.failed {
                let text = format!("  {}", path.display());
                push_wrapped(&mut lines, &text, Style::new(), 4, width);
                push_wrapped(&mut lines, &format!("    {err}"), dim(), 4, width);
            }
        }
    }
    draw_scrollable(frame, body_area, app, "Summary", lines);
    if celebrate {
        draw_confetti(frame, hero_area.union(body_area), elapsed);
    }
    frame.render_widget(
        hints(&[("b", "back to results"), ("r", "rescan"), ("q", "quit")]),
        hint_area,
    );
}

/// The amount moved, in large characters that count up when the screen opens.
fn draw_hero(frame: &mut Frame, area: Rect, bytes: u64, dry_run: bool, elapsed: Duration) {
    let progress = (elapsed.as_secs_f64() / 0.9).min(1.0);
    let eased = 1.0 - (1.0 - progress).powi(3);
    let shown = if progress < 1.0 {
        (bytes as f64 * eased) as u64
    } else {
        bytes
    };
    let phase = -elapsed.min(CELEBRATION).as_secs_f32() * 0.25;

    let mut lines = vec![Line::default()];
    for row in art::big_number(&size(shown)) {
        let width = row.chars().count();
        lines.push(Line::from(theme::gradient_spans(&row, width, phase)));
    }
    let caption = if dry_run {
        "would move to the Trash"
    } else {
        "moved to the Trash"
    };
    lines.push(Line::styled(caption, dim()));
    frame.render_widget(Paragraph::new(lines).centered(), area);
}

/// Confetti falling over the empty parts of `area`. Text is never covered.
fn draw_confetti(frame: &mut Frame, area: Rect, elapsed: Duration) {
    if elapsed >= CELEBRATION || area.is_empty() {
        return;
    }
    const PIECES: [&str; 5] = ["✦", "•", "▪", "✧", "·"];
    let time = elapsed.as_secs_f32();
    for i in 0..70u32 {
        // Scrambles the index into fixed but irregular values for each piece.
        let seed = (i + 1).wrapping_mul(2_654_435_761);
        let part = |shift: u32| (seed >> shift & 0xff) as f32 / 255.0;
        let y = (time - part(8) * 1.5) * (6.0 + part(16) * 8.0);
        let x = part(24) * f32::from(area.width) + (time * 3.0 + i as f32).sin();
        if x < 0.0 || y < 0.0 || x >= f32::from(area.width) || y >= f32::from(area.height) {
            continue;
        }
        let position = (area.x + x as u16, area.y + y as u16);
        if let Some(cell) = frame.buffer_mut().cell_mut(position) {
            if cell.symbol() == " " {
                cell.set_symbol(PIECES[i as usize % PIECES.len()])
                    .set_fg(theme::gradient(part(4)));
            }
        }
    }
}

fn draw_help(frame: &mut Frame) {
    let lines: Vec<Line> = HELP
        .iter()
        .map(|(key, action)| {
            Line::from(vec![
                Span::styled(
                    format!(" {key:<15}"),
                    bold(Style::new().fg(theme::gradient(0.0))),
                ),
                Span::raw(*action),
            ])
        })
        .collect();
    let area = centered(frame.area(), 52, HELP.len() as u16 + 2);
    let block = panel()
        .border_style(Style::new().fg(theme::gradient(0.25)))
        .title(Span::styled(" Keys ", bold(theme::text())))
        .title_bottom(Span::styled(" any key closes ", dim()));
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines).style(theme::base()).block(block),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Candidate;
    use crate::tui::ScanMode;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use std::path::PathBuf;
    use std::time::Instant;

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
        for hint in [
            "Space  select",
            "d  clean",
            "q  quit",
            "?  help",
            "Enter  fold",
        ] {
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

    #[test]
    fn confetti_never_covers_text() {
        let mut app = app_with_duplicates(3);
        app.dry_run = false;
        // Its kept copy doesn't exist, so the cleaner would refuse the batch.
        app.batches[0].keep = None;
        app.clean_total = 3;
        app.done_summary = Some(crate::cleaner::clean(&app.batches, true, || true));
        app.screen = Screen::Done;
        let text = |s: &str| -> String { s.chars().filter(char::is_ascii_alphanumeric).collect() };

        app.finished_at = None;
        let still = screen(&mut app, 80, 24);
        app.finished_at = Instant::now().checked_sub(Duration::from_millis(1500));
        let falling = screen(&mut app, 80, 24);
        assert_ne!(still, falling);
        assert_eq!(text(&still), text(&falling));
    }

    #[test]
    fn cursor_stays_visible_while_moving() {
        let mut app = App::new(PathBuf::from("/home"), true, ScanMode::Full);
        let batch = app_with_duplicates(1).batches.remove(0);
        app.scan_finished(vec![batch; 200]);
        for delta in [150, -30, 1_000, -1_000] {
            app.move_cursor(delta);
            assert!(screen(&mut app, 80, 24).contains('▌'));
        }
    }

    #[test]
    fn bar_is_precise_and_bounded() {
        assert_eq!(bar(0.0, 8), "");
        assert_eq!(bar(0.5, 1), "▌");
        assert_eq!(bar(7.0, 3), "███");
    }

    #[test]
    fn thousands_are_separated() {
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }
}
