//! `[colours]` for the webview: each role set in the configuration becomes
//! a CSS colour (`#rrggbb`); unset ones (and `default`) are left to the
//! GUI's own light and dark defaults. Terminal colour names map to a fixed
//! palette readable on both backgrounds, indexes to the xterm 256 colours.

use exlibrust_core::config::{Colour, Colours};
use serde::Serialize;

/// The colour roles as CSS colours; `None` keeps the GUI default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CssColours {
    /// Titles, headings, focus, progress.
    pub accent: Option<String>,
    /// Confirmation messages.
    pub success: Option<String>,
    /// Warnings.
    pub warning: Option<String>,
    /// Errors and missing files.
    pub error: Option<String>,
    /// Secondary text.
    pub muted: Option<String>,
    /// Background of selected books.
    pub selection: Option<String>,
}

/// The 16 ANSI colours, in index order.
const ANSI: [(u8, u8, u8); 16] = [
    (0x00, 0x00, 0x00), // black
    (0xc0, 0x39, 0x2b), // red
    (0x2e, 0x8b, 0x57), // green
    (0xb8, 0x86, 0x0b), // yellow
    (0x2f, 0x6f, 0xb3), // blue
    (0xa3, 0x47, 0xa3), // magenta
    (0x1a, 0x8f, 0x9e), // cyan
    (0x8a, 0x8f, 0x94), // gray
    (0x5c, 0x61, 0x66), // dark gray
    (0xe0, 0x60, 0x5a), // light red
    (0x4f, 0xbf, 0x6f), // light green
    (0xe5, 0xc0, 0x4b), // light yellow
    (0x5b, 0x9b, 0xd5), // light blue
    (0xc7, 0x7d, 0xc7), // light magenta
    (0x48, 0xc1, 0xcf), // light cyan
    (0xff, 0xff, 0xff), // white
];

/// The CSS colours of `colours`.
pub fn css_colours(colours: &Colours) -> CssColours {
    let css = |colour: Option<Colour>| colour.and_then(css);
    CssColours {
        accent: css(colours.accent),
        success: css(colours.success),
        warning: css(colours.warning),
        error: css(colours.error),
        muted: css(colours.muted),
        selection: css(colours.selection),
    }
}

/// `#rrggbb` for a colour, `None` for the default one.
fn css(colour: Colour) -> Option<String> {
    let (red, green, blue) = match colour {
        Colour::Reset => return None,
        Colour::Black => ANSI[0],
        Colour::Red => ANSI[1],
        Colour::Green => ANSI[2],
        Colour::Yellow => ANSI[3],
        Colour::Blue => ANSI[4],
        Colour::Magenta => ANSI[5],
        Colour::Cyan => ANSI[6],
        Colour::Gray => ANSI[7],
        Colour::DarkGray => ANSI[8],
        Colour::LightRed => ANSI[9],
        Colour::LightGreen => ANSI[10],
        Colour::LightYellow => ANSI[11],
        Colour::LightBlue => ANSI[12],
        Colour::LightMagenta => ANSI[13],
        Colour::LightCyan => ANSI[14],
        Colour::White => ANSI[15],
        Colour::Indexed(index) => indexed(index),
        Colour::Rgb(red, green, blue) => (red, green, blue),
    };
    Some(format!("#{red:02x}{green:02x}{blue:02x}"))
}

/// An xterm 256-colour index: the 16 ANSI colours, a 6 × 6 × 6 cube, then
/// 24 greys.
fn indexed(index: u8) -> (u8, u8, u8) {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    match index {
        0..=15 => ANSI[usize::from(index)],
        16..=231 => {
            let cube = index - 16;
            (
                LEVELS[usize::from(cube / 36)],
                LEVELS[usize::from(cube / 6 % 6)],
                LEVELS[usize::from(cube % 6)],
            )
        }
        _ => {
            let grey = 8 + (index - 232) * 10;
            (grey, grey, grey)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_roles_become_css_colours_or_stay_default() {
        let colours = Colours {
            accent: Some(Colour::Rgb(255, 128, 0)),
            error: Some(Colour::Red),
            muted: Some(Colour::Reset),
            selection: Some(Colour::Indexed(196)),
            ..Colours::default()
        };
        let css = css_colours(&colours);
        assert_eq!(css.accent.as_deref(), Some("#ff8000"));
        assert_eq!(css.error.as_deref(), Some("#c0392b"));
        assert_eq!(css.muted, None);
        assert_eq!(css.success, None);
        assert_eq!(css.selection.as_deref(), Some("#ff0000"));
        assert_eq!(css_colours(&Colours::default()), CssColours::default());
    }

    #[test]
    fn test_xterm_indexes() {
        assert_eq!(indexed(4), ANSI[4]);
        assert_eq!(indexed(16), (0, 0, 0));
        assert_eq!(indexed(231), (255, 255, 255));
        assert_eq!(indexed(232), (8, 8, 8));
        assert_eq!(indexed(255), (238, 238, 238));
    }
}
