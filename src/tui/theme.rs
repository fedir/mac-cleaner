//! Colors shared by all screens. The app paints its own dark background, so contrast doesn't
//! depend on the terminal's theme.

use std::sync::OnceLock;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

use crate::model::{Category, DevKind};

type Rgb = (u8, u8, u8);

/// The brand gradient. It wraps around, so it can flow endlessly.
const GRADIENT: [Rgb; 4] = [
    (56, 215, 240),
    (150, 140, 255),
    (245, 115, 190),
    (255, 180, 100),
];

fn truecolor() -> bool {
    static TRUECOLOR: OnceLock<bool> = OnceLock::new();
    *TRUECOLOR.get_or_init(|| {
        std::env::var("COLORTERM").is_ok_and(|v| v.contains("truecolor") || v.contains("24bit"))
    })
}

fn color(rgb: Rgb) -> Color {
    if truecolor() {
        Color::Rgb(rgb.0, rgb.1, rgb.2)
    } else {
        Color::Indexed(nearest_indexed(rgb))
    }
}

/// The closest color of the 256-color palette, for terminals without 24-bit color.
fn nearest_indexed((r, g, b): Rgb) -> u8 {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let distance = |x: Rgb| {
        let d = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
        d(x.0, r) + d(x.1, g) + d(x.2, b)
    };
    let cube = (0..216u8).map(|i| {
        let level = |n: u8| LEVELS[usize::from(n % 6)];
        (16 + i, (level(i / 36), level(i / 6), level(i)))
    });
    let grays = (0..24u8).map(|i| (232 + i, (8 + i * 10, 8 + i * 10, 8 + i * 10)));
    cube.chain(grays)
        .min_by_key(|(_, rgb)| distance(*rgb))
        .map_or(15, |(index, _)| index)
}

pub fn base() -> Style {
    text().bg(color((17, 18, 30)))
}

pub fn text() -> Style {
    Style::new().fg(color((225, 228, 245)))
}

pub fn dim() -> Style {
    Style::new().fg(color((140, 146, 180)))
}

pub fn border() -> Style {
    Style::new().fg(color((75, 80, 125)))
}

pub fn good() -> Style {
    Style::new().fg(color((95, 230, 165)))
}

pub fn warn() -> Style {
    Style::new().fg(color((255, 200, 95)))
}

pub fn bad() -> Style {
    Style::new().fg(color((255, 120, 135)))
}

pub fn cursor() -> Style {
    Style::new()
        .bg(color((48, 50, 88)))
        .add_modifier(Modifier::BOLD)
}

pub fn key() -> Style {
    Style::new()
        .fg(color((215, 220, 255)))
        .bg(color((60, 62, 110)))
        .add_modifier(Modifier::BOLD)
}

/// A filled label, such as the dry-run marker.
pub fn badge() -> Style {
    Style::new()
        .fg(color((17, 18, 30)))
        .bg(color((255, 200, 95)))
        .add_modifier(Modifier::BOLD)
}

pub fn category(cat: Category) -> Color {
    color(match cat {
        Category::CacheLogs => (56, 215, 240),
        Category::LargeOld => (255, 165, 90),
        Category::Duplicates => (245, 115, 190),
        Category::DevClutter(DevKind::NodeModules) => (110, 225, 130),
        Category::DevClutter(DevKind::RustTarget) => (240, 120, 95),
        Category::DevClutter(DevKind::BuildDir) => (245, 215, 95),
        Category::DevClutter(DevKind::PythonEnv) => (105, 155, 255),
        Category::DevClutter(DevKind::GitRepo) => (165, 145, 255),
    })
}

/// The gradient's color at `position`, where each whole number is one full cycle.
pub fn gradient(position: f32) -> Color {
    let scaled = position.rem_euclid(1.0) * GRADIENT.len() as f32;
    let index = scaled as usize % GRADIENT.len();
    let (from, to) = (GRADIENT[index], GRADIENT[(index + 1) % GRADIENT.len()]);
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * scaled.fract()) as u8;
    color((mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2)))
}

/// Colors `text` along the gradient, which spans `width` columns and is shifted by `phase`.
pub fn gradient_spans(text: &str, width: usize, phase: f32) -> Vec<Span<'static>> {
    text.chars()
        .enumerate()
        .map(|(i, c)| {
            // Three quarters of a cycle: the full one would end on the color it started with.
            let position = i as f32 / width.max(1) as f32 * 0.75 + phase;
            Span::styled(c.to_string(), Style::new().fg(gradient(position)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_indexed_picks_exact_palette_colors() {
        assert_eq!(nearest_indexed((0, 0, 0)), 16);
        assert_eq!(nearest_indexed((255, 0, 0)), 196);
        assert_eq!(nearest_indexed((255, 255, 255)), 231);
        assert_eq!(nearest_indexed((18, 18, 18)), 233);
    }
}
