//! Large lettering made of block characters.

const LOGO_HEIGHT: usize = 6;
const NUMBER_HEIGHT: usize = 3;

/// Spells `word` in large letters. Only the letters of the app's name exist.
pub fn logo(word: &str) -> [String; LOGO_HEIGHT] {
    join(word, logo_glyph, "")
}

/// Writes a formatted size such as `1.5 GiB` in large characters.
pub fn big_number(text: &str) -> [String; NUMBER_HEIGHT] {
    join(text, number_glyph, " ")
}

fn join<const N: usize>(
    text: &str,
    glyph: fn(char) -> [&'static str; N],
    gap: &str,
) -> [String; N] {
    let glyphs: Vec<_> = text.chars().map(glyph).collect();
    std::array::from_fn(|row| {
        let parts: Vec<&str> = glyphs.iter().map(|g| g[row]).collect();
        parts.join(gap)
    })
}

#[rustfmt::skip]
fn logo_glyph(c: char) -> [&'static str; LOGO_HEIGHT] {
    match c {
        'M' => ["███╗   ███╗", "████╗ ████║", "██╔████╔██║", "██║╚██╔╝██║", "██║ ╚═╝ ██║", "╚═╝     ╚═╝"],
        'A' => [" █████╗ ", "██╔══██╗", "███████║", "██╔══██║", "██║  ██║", "╚═╝  ╚═╝"],
        'C' => [" ██████╗", "██╔════╝", "██║     ", "██║     ", "╚██████╗", " ╚═════╝"],
        'L' => ["██╗     ", "██║     ", "██║     ", "██║     ", "███████╗", "╚══════╝"],
        'E' => ["███████╗", "██╔════╝", "█████╗  ", "██╔══╝  ", "███████╗", "╚══════╝"],
        'N' => ["███╗   ██╗", "████╗  ██║", "██╔██╗ ██║", "██║╚██╗██║", "██║ ╚████║", "╚═╝  ╚═══╝"],
        'R' => ["██████╗ ", "██╔══██╗", "██████╔╝", "██╔══██╗", "██║  ██║", "╚═╝  ╚═╝"],
        _ => ["  "; LOGO_HEIGHT],
    }
}

#[rustfmt::skip]
fn number_glyph(c: char) -> [&'static str; NUMBER_HEIGHT] {
    match c {
        '0' => ["█▀█", "█ █", "▀▀▀"],
        '1' => ["▀█ ", " █ ", "▀▀▀"],
        '2' => ["▀▀█", "█▀▀", "▀▀▀"],
        '3' => ["▀▀█", " ▀█", "▀▀▀"],
        '4' => ["█ █", "▀▀█", "  ▀"],
        '5' => ["█▀▀", "▀▀█", "▀▀▀"],
        '6' => ["█▀▀", "█▀█", "▀▀▀"],
        '7' => ["▀▀█", "  █", "  ▀"],
        '8' => ["█▀█", "█▀█", "▀▀▀"],
        '9' => ["█▀█", "▀▀█", "▀▀▀"],
        '.' => [" ", " ", "▀"],
        'K' => ["█ █", "█▀▄", "▀ ▀"],
        'M' => ["█▄ ▄█", "█ ▀ █", "▀   ▀"],
        'G' => ["█▀▀", "█ █", "▀▀▀"],
        'T' => ["▀█▀", " █ ", " ▀ "],
        'i' => ["▀", "█", "▀"],
        'B' => ["█▀▄", "█▀▄", "▀▀ "],
        _ => [" "; NUMBER_HEIGHT],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_aligned(rows: &[String]) {
        let widths: Vec<usize> = rows.iter().map(|r| r.chars().count()).collect();
        assert!(widths.iter().all(|w| *w == widths[0]), "{widths:?}");
    }

    #[test]
    fn every_glyph_has_rows_of_equal_width() {
        for c in "MACLENR".chars() {
            assert_aligned(&logo(&c.to_string()));
        }
        for c in "0123456789.KMGTiB ".chars() {
            assert_aligned(&big_number(&c.to_string()));
        }
    }
}
