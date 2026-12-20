//! Interface colours (`[colours]`): names, `#rrggbb` or 256-colour indexes.

use toml_span::value::{Table, ValueInner};

use super::fields::Reader;
use crate::Result;

/// A terminal colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colour {
    /// The terminal's default colour.
    Reset,
    /// ANSI black.
    Black,
    /// ANSI red.
    Red,
    /// ANSI green.
    Green,
    /// ANSI yellow.
    Yellow,
    /// ANSI blue.
    Blue,
    /// ANSI magenta.
    Magenta,
    /// ANSI cyan.
    Cyan,
    /// ANSI white (light grey on most terminals).
    Gray,
    /// ANSI bright black.
    DarkGray,
    /// ANSI bright red.
    LightRed,
    /// ANSI bright green.
    LightGreen,
    /// ANSI bright yellow.
    LightYellow,
    /// ANSI bright blue.
    LightBlue,
    /// ANSI bright magenta.
    LightMagenta,
    /// ANSI bright cyan.
    LightCyan,
    /// ANSI bright white.
    White,
    /// One of the 256 indexed colours.
    Indexed(u8),
    /// True colour.
    Rgb(u8, u8, u8),
}

/// Colour names, compared without case, `-`, `_` or spaces (`grey` too).
const COLOUR_NAMES: [(&str, Colour); 18] = [
    ("default", Colour::Reset),
    ("reset", Colour::Reset),
    ("black", Colour::Black),
    ("red", Colour::Red),
    ("green", Colour::Green),
    ("yellow", Colour::Yellow),
    ("blue", Colour::Blue),
    ("magenta", Colour::Magenta),
    ("cyan", Colour::Cyan),
    ("gray", Colour::Gray),
    ("darkgray", Colour::DarkGray),
    ("lightred", Colour::LightRed),
    ("lightgreen", Colour::LightGreen),
    ("lightyellow", Colour::LightYellow),
    ("lightblue", Colour::LightBlue),
    ("lightmagenta", Colour::LightMagenta),
    ("lightcyan", Colour::LightCyan),
    ("white", Colour::White),
];

impl Colour {
    /// Parses a name (`cyan`, `light-red`, `dark grey`, `default`), a
    /// `#rrggbb` hex value or an index from 0 to 255.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::config::Colour;
    ///
    /// assert_eq!(Colour::parse("Light-Red"), Some(Colour::LightRed));
    /// assert_eq!(Colour::parse("#ff8000"), Some(Colour::Rgb(255, 128, 0)));
    /// assert_eq!(Colour::parse("208"), Some(Colour::Indexed(208)));
    /// assert_eq!(Colour::parse("mauve"), None);
    /// ```
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if let Some(hex) = text.strip_prefix('#') {
            if hex.len() != 6 || !hex.is_ascii() {
                return None;
            }
            let channel = |index: usize| u8::from_str_radix(&hex[index..index + 2], 16).ok();
            return Some(Self::Rgb(channel(0)?, channel(2)?, channel(4)?));
        }
        if let Ok(index) = text.parse::<u8>() {
            return Some(Self::Indexed(index));
        }
        let name: String = text
            .chars()
            .filter(|character| !matches!(character, '-' | '_' | ' '))
            .collect::<String>()
            .to_ascii_lowercase()
            .replace("grey", "gray");
        COLOUR_NAMES
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, colour)| *colour)
    }
}

/// Colours of the interface (`[colours]`); `None` keeps the default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Colours {
    /// Titles, keys, headings, progress (default cyan).
    pub accent: Option<Colour>,
    /// Confirmation messages (default green).
    pub success: Option<Colour>,
    /// Warnings (default yellow).
    pub warning: Option<Colour>,
    /// Errors and missing files (default red).
    pub error: Option<Colour>,
    /// Secondary text (default: dimmed).
    pub muted: Option<Colour>,
    /// Background of the selected row (default: reversed video).
    pub selection: Option<Colour>,
}

/// Keys of `[colours]`.
const COLOUR_KEYS: [&str; 6] = [
    "accent",
    "success",
    "warning",
    "error",
    "muted",
    "selection",
];

/// Reads `[colours]`.
pub(super) fn parse_colours(reader: &Reader<'_>, table: &Table<'_>) -> Result<Colours> {
    reader.only_keys(table, "colours.", &COLOUR_KEYS)?;
    let mut colours = Colours::default();
    for key in COLOUR_KEYS {
        let Some(value) = table.get(key) else {
            continue;
        };
        let colour = match value.as_ref() {
            ValueInner::String(text) => Colour::parse(text),
            ValueInner::Integer(number) => u8::try_from(*number).ok().map(Colour::Indexed),
            _ => None,
        }
        .ok_or_else(|| {
            reader.error(
                value.span,
                &format!(
                    "colours.{key}: expected a colour name, \"#rrggbb\" or an index from 0 to 255"
                ),
            )
        })?;
        let slot = match key {
            "accent" => &mut colours.accent,
            "success" => &mut colours.success,
            "warning" => &mut colours.warning,
            "error" => &mut colours.error,
            "muted" => &mut colours.muted,
            _ => &mut colours.selection,
        };
        *slot = Some(colour);
    }
    Ok(colours)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_colour_parse() {
        assert_eq!(Colour::parse("cyan"), Some(Colour::Cyan));
        assert_eq!(Colour::parse("Dark Grey"), Some(Colour::DarkGray));
        assert_eq!(Colour::parse("light_magenta"), Some(Colour::LightMagenta));
        assert_eq!(Colour::parse("default"), Some(Colour::Reset));
        assert_eq!(Colour::parse("#0a0B0c"), Some(Colour::Rgb(10, 11, 12)));
        assert_eq!(Colour::parse("0"), Some(Colour::Indexed(0)));
        assert_eq!(Colour::parse("256"), None);
        assert_eq!(Colour::parse("#12345"), None);
        assert_eq!(Colour::parse("#gggggg"), None);
        assert_eq!(Colour::parse("#ééé"), None);
    }
}
