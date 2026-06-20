use humansize::{format_size, BINARY};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;

use crate::model::{Batch, Category};

use super::app::{App, Row, Screen};

pub fn draw(frame: &mut Frame, app: &App) {
    match app.screen {
        Screen::Scanning => draw_scanning(frame, app),
        Screen::Results => draw_results(frame, app),
        Screen::Confirm => draw_confirm(frame, app),
        Screen::Done => draw_done(frame, app),
    }
}

fn draw_scanning(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let elapsed = app.scan_started.elapsed().as_secs();
    let text = format!(
        "{} Scanning your home directory for cleanup candidates… ({elapsed}s)",
        app.spinner_char()
    );
    let p = Paragraph::new(text).block(Block::default().borders(Borders::ALL).title("mac-cleaner"));
    frame.render_widget(p, centered(area, 60, 3));
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    Rect {
        x: area.x + x,
        y: area.y + y,
        width,
        height,
    }
}

fn draw_results(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(3)])
        .split(area);

    if app.rows.is_empty() {
        let body = Paragraph::new(app.empty_message())
            .wrap(Wrap { trim: true })
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title("mac-cleaner — Results"),
            );
        frame.render_widget(body, chunks[0]);

        let footer = Paragraph::new("q quit").block(Block::default().borders(Borders::ALL));
        frame.render_widget(footer, chunks[1]);
        return;
    }

    let items: Vec<ListItem> = app
        .rows
        .iter()
        .map(|row| {
            let line = match row {
                Row::Header(cat) => {
                    let total = app.category_total(*cat);
                    let collapsed = if app.collapsed.contains(cat) {
                        "▶"
                    } else {
                        "▼"
                    };
                    Line::from(Span::styled(
                        format!(
                            "{collapsed} {}  —  {}",
                            cat.title(),
                            format_size(total, BINARY)
                        ),
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD),
                    ))
                }
                Row::Item(idx) => {
                    let b = &app.batches[*idx];
                    let check = if b.selected { "[x]" } else { "[ ]" };
                    let kind = if b.items.first().is_some_and(|c| c.is_dir) {
                        "dir "
                    } else {
                        "file"
                    };
                    let mut spans = vec![
                        Span::raw(format!(
                            "   {check} {kind} {:>10}  ",
                            format_size(b.total_size(), BINARY)
                        )),
                        Span::raw(b.label.clone()),
                    ];
                    if let Some(note) = &b.note {
                        spans.push(Span::styled(
                            format!("  ({note})"),
                            Style::default().fg(Color::DarkGray),
                        ));
                    }
                    Line::from(spans)
                }
            };
            ListItem::new(line)
        })
        .collect();

    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title("mac-cleaner — Results"),
        )
        .highlight_style(Style::default().bg(Color::DarkGray));
    let mut state = ListState::default();
    state.select(Some(app.cursor));
    frame.render_stateful_widget(list, chunks[0], &mut state);

    let footer = format!(
        "↑/↓ move · Space toggle/select category · Enter collapse category · a select all safe · c clear · d clean ({} selected, {}) · q quit",
        app.selected_count(),
        format_size(app.selected_total(), BINARY)
    );
    let footer_p = Paragraph::new(footer)
        .wrap(Wrap { trim: true })
        .block(Block::default().borders(Borders::ALL));
    frame.render_widget(footer_p, chunks[1]);
}

fn draw_confirm(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(3),
            Constraint::Length(if app.dry_run { 5 } else { 4 }),
        ])
        .split(area);

    // Reserve a couple of lines for a "...and N more" footer if the list won't fit.
    let visible_rows = chunks[0].height.saturating_sub(2) as usize;
    let selected: Vec<&Batch> = app.batches.iter().filter(|b| b.selected).collect();

    // For duplicates, show the *full* path of both the file being kept and every file being
    // removed — an abbreviated "~/..." label isn't enough when confirming a delete.
    const ITEM_CAP: usize = 8;
    let duplicate_block = |b: &Batch| -> Vec<Line<'static>> {
        let mut block = vec![Line::from(format!(
            "  {} — {} duplicate copy(ies) found",
            format_size(b.total_size(), BINARY),
            b.items.len()
        ))];
        if let Some(keep) = &b.keep {
            block.push(Line::from(Span::styled(
                format!("      keep:   {}", keep.display()),
                Style::default().fg(Color::Green),
            )));
        }
        for item in b.items.iter().take(ITEM_CAP) {
            block.push(Line::from(Span::styled(
                format!("      remove: {}", item.path.display()),
                Style::default().fg(Color::Red),
            )));
        }
        if b.items.len() > ITEM_CAP {
            block.push(Line::from(Span::styled(
                format!(
                    "      …and {} more copy(ies) of this file",
                    b.items.len() - ITEM_CAP
                ),
                Style::default().fg(Color::DarkGray),
            )));
        }
        block
    };

    let mut lines = Vec::new();
    let mut rendered = 0usize;
    let budget = visible_rows.saturating_sub(1).max(1);
    for b in &selected {
        let block = if b.category == Category::Duplicates {
            duplicate_block(b)
        } else {
            vec![Line::from(format!(
                "  {} — {}",
                format_size(b.total_size(), BINARY),
                b.label
            ))]
        };
        if rendered > 0 && lines.len() + block.len() > budget {
            break;
        }
        lines.extend(block);
        rendered += 1;
    }
    if rendered < selected.len() {
        lines.push(Line::from(Span::styled(
            format!("  …and {} more item(s)", selected.len() - rendered),
            Style::default().fg(Color::DarkGray),
        )));
    }

    let body = Paragraph::new(lines).wrap(Wrap { trim: true }).block(
        Block::default()
            .borders(Borders::ALL)
            .title("Confirm cleanup"),
    );
    frame.render_widget(body, chunks[0]);

    let mut footer_lines = vec![Line::from(format!(
        "Move {} selected item(s) to Trash, reclaiming {}?",
        app.selected_count(),
        format_size(app.selected_total(), BINARY)
    ))];
    if app.dry_run {
        footer_lines.push(Line::from(Span::styled(
            "DRY RUN: nothing will actually be moved.",
            Style::default().fg(Color::Yellow),
        )));
    }
    footer_lines.push(Line::from(
        "y = confirm (moves to Trash, recoverable from Finder) · n/Esc = back",
    ));
    let footer = Paragraph::new(footer_lines).block(Block::default().borders(Borders::ALL));
    frame.render_widget(footer, chunks[1]);
}

fn draw_done(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(3)])
        .split(area);

    let mut lines = Vec::new();
    if let Some(summary) = &app.done_summary {
        let verb = if app.dry_run {
            "Would reclaim"
        } else {
            "Reclaimed"
        };
        lines.push(Line::from(format!(
            "{verb} {} across {} item(s).",
            format_size(summary.bytes_reclaimed, BINARY),
            summary.trashed.len()
        )));
        if let Some(report_path) = &app.report_path {
            lines.push(Line::from(Span::styled(
                format!("Report written to: {}", report_path.display()),
                Style::default().fg(Color::DarkGray),
            )));
        }
        if !summary.failed.is_empty() {
            let visible_rows = chunks[0].height.saturating_sub(5) as usize;
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                format!("{} item(s) failed:", summary.failed.len()),
                Style::default().fg(Color::Red),
            )));
            let show = visible_rows.max(1);
            for (path, err) in summary.failed.iter().take(show) {
                lines.push(Line::from(format!("  {} — {err}", path.display())));
            }
            if summary.failed.len() > show {
                lines.push(Line::from(format!(
                    "  …and {} more",
                    summary.failed.len() - show
                )));
            }
        }
    }

    let body = Paragraph::new(lines)
        .wrap(Wrap { trim: true })
        .block(Block::default().borders(Borders::ALL).title("Done"));
    frame.render_widget(body, chunks[0]);

    let footer =
        Paragraph::new("r = rescan · q = quit").block(Block::default().borders(Borders::ALL));
    frame.render_widget(footer, chunks[1]);
}
