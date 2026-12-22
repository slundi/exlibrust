//! Volume numbers in file names and titles: `v01`, `v.01`, `Vol. 1`,
//! `Volume 1`, `T01`, `Tome 1`, `#001`.

use std::ops::Range;

/// Markers spelled out, followed by an optional `.`, spaces and the number.
const WORDS: [&str; 3] = ["volume", "tome", "vol"];
/// One-letter markers, followed by the number at once (`v01`, `T.01`).
const LETTERS: [char; 2] = ['v', 't'];
/// Largest volume number accepted (`#20000` is not a volume).
const MAX_VOLUME: f32 = 9999.0;

/// A volume number found in a text.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Found {
    /// Bytes of the marker and the number.
    pub(super) span: Range<usize>,
    /// The number (fractional for specials, `v01.5`).
    pub(super) number: f32,
}

/// The volume number in a file name or a title.
///
/// Volume markers (`v`, `vol`, `volume`, `t`, `tome`, any case) win over an
/// issue number (`#001`); the first one found is taken. A marker must start
/// a word, so `Part 2` or `x264` hold none.
///
/// # Examples
///
/// ```
/// use exlibrust_core::matching::volume_number;
///
/// assert_eq!(volume_number("Berserk v01.cbz"), Some(1.0));
/// assert_eq!(volume_number("Astérix - T12 - Le Combat des chefs"), Some(12.0));
/// assert_eq!(volume_number("Saga #003 [v2]"), Some(2.0));
/// assert_eq!(volume_number("Watchmen #001"), Some(1.0));
/// assert_eq!(volume_number("Dune (1965)"), None);
/// ```
#[must_use]
pub fn volume_number(text: &str) -> Option<f32> {
    find_volume(text).map(|found| found.number)
}

/// Where the volume number of `text` is, as [`volume_number`] reads it.
pub(super) fn find_volume(text: &str) -> Option<Found> {
    let lower = text.to_ascii_lowercase();
    word_starts(&lower)
        .find_map(|start| volume_at(&lower, start))
        .or_else(|| {
            word_starts(&lower)
                .filter(|start| lower[*start..].starts_with('#'))
                .find_map(|start| number_at(&lower, start + 1, start))
        })
}

/// `text` without its volume marker and number, e.g. `Berserk, Vol. 1:
/// The Black Swordsman` → `Berserk, : The Black Swordsman`; `None` when it
/// holds none or nothing else.
pub(super) fn strip_volume(text: &str) -> Option<String> {
    let found = find_volume(text)?;
    let rest = format!(
        "{} {}",
        text[..found.span.start].trim_end(),
        text[found.span.end..].trim_start()
    );
    let rest = rest.trim_matches(|character: char| {
        character.is_whitespace() || matches!(character, ',' | '-' | '_' | ':' | '.' | '–' | '—')
    });
    (!rest.is_empty()).then(|| rest.to_owned())
}

/// Byte offsets where a word starts: the start, or after a character that
/// is not a letter or a digit.
fn word_starts(text: &str) -> impl Iterator<Item = usize> + '_ {
    let mut previous_alphanumeric = false;
    text.char_indices().filter_map(move |(index, character)| {
        let starts = !previous_alphanumeric;
        previous_alphanumeric = character.is_alphanumeric();
        starts.then_some(index)
    })
}

/// A volume marker and its number at `start` of the lowercase `text`.
fn volume_at(text: &str, start: usize) -> Option<Found> {
    let rest = &text[start..];
    for word in WORDS {
        if let Some(after) = rest.strip_prefix(word) {
            let skipped = after.len() - after.trim_start_matches('.').len();
            let after_dot = &after[skipped..];
            let spaces = after_dot.len() - after_dot.trim_start_matches([' ', '_']).len();
            if let Some(found) = number_at(text, start + word.len() + skipped + spaces, start) {
                return Some(found);
            }
        }
    }
    let letter = rest.chars().next()?;
    if !LETTERS.contains(&letter) {
        return None;
    }
    let dot = usize::from(rest[1..].starts_with('.'));
    let found = number_at(text, start + 1 + dot, start)?;
    // `v2ray`, `t3st`: a letter right after the number is not a volume.
    let next = text[found.span.end..].chars().next();
    (!next.is_some_and(char::is_alphabetic)).then_some(found)
}

/// The number starting at `at` (1 to 4 digits, then an optional `.5`),
/// reported from `start` (the marker).
fn number_at(text: &str, at: usize, start: usize) -> Option<Found> {
    let rest = text.get(at..)?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 4 {
        return None;
    }
    let mut end = at + digits;
    let decimals = rest[digits..].strip_prefix('.').map_or(0, |after| {
        after.bytes().take_while(u8::is_ascii_digit).count()
    });
    if decimals > 0 {
        end += 1 + decimals;
    }
    let number: f32 = text[at..end].parse().ok()?;
    (number <= MAX_VOLUME).then_some(Found {
        span: start..end,
        number,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_volume_number_reads_every_marker() {
        for (text, number) in [
            ("Berserk v01", 1.0),
            ("Berserk_v.02.cbz", 2.0),
            ("Berserk Vol. 3", 3.0),
            ("Berserk vol 4", 4.0),
            ("Berserk Vol.5", 5.0),
            ("Berserk Volume 06", 6.0),
            ("Berserk volume_7", 7.0),
            ("Astérix T08", 8.0),
            ("Astérix t.9", 9.0),
            ("Astérix Tome 10", 10.0),
            ("Saga #011", 11.0),
            ("One Piece v12.5", 12.5),
            ("[Group] Title - v13 [1080p]", 13.0),
        ] {
            assert_eq!(volume_number(text), Some(number), "{text}");
        }
    }

    #[test]
    fn test_volume_number_ignores_look_alikes() {
        for text in [
            "Dune (1965)",
            "Part 2",
            "x264",
            "Volcano 3",
            "Tomes",
            "v2ray",
            "Batman #12345",
            "Le Petit Prince",
            "vol.",
            "",
        ] {
            assert_eq!(volume_number(text), None, "{text}");
        }
    }

    #[test]
    fn test_volume_markers_win_over_issue_numbers() {
        assert_eq!(volume_number("Saga #003 v2"), Some(2.0));
        assert_eq!(volume_number("Saga v2 #003"), Some(2.0));
        assert_eq!(volume_number("Saga #003 #004"), Some(3.0));
    }

    #[test]
    fn test_find_volume_reports_the_span() {
        let found = find_volume("Berserk Vol. 1: The Black Swordsman").unwrap();
        assert_eq!(found.span, 8..14);
        assert_eq!(found.number, 1.0);
        // Multi-byte characters before the marker.
        let found = find_volume("Ästhetik T2").unwrap();
        assert_eq!(&"Ästhetik T2"[found.span], "T2");
    }

    #[test]
    fn test_strip_volume_keeps_the_rest() {
        assert_eq!(
            strip_volume("Berserk, Vol. 1: The Black Swordsman").as_deref(),
            Some("Berserk, : The Black Swordsman")
        );
        assert_eq!(strip_volume("Berserk T01").as_deref(), Some("Berserk"));
        assert_eq!(strip_volume("Vol. 1"), None);
        assert_eq!(strip_volume("Berserk"), None);
    }
}
