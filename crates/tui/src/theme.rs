//! Interface colours (`[colours]` in the configuration).
//!
//! The theme is chosen once at start-up ([`install`]) and read by every view
//! through [`theme`], so rendering functions do not need it as a parameter.

use std::sync::OnceLock;

use exlibrust_core::config::{Colour, Colours};
use ratatui::{
    style::{Color, Modifier, Style},
    text::Span,
};

static THEME: OnceLock<Theme> = OnceLock::new();

/// Styles of the interface roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    /// Titles, keys, headings, progress.
    pub accent: Style,
    /// Confirmations.
    pub success: Style,
    /// Warnings.
    pub warning: Style,
    /// Errors, missing files.
    pub error: Style,
    /// Secondary text.
    pub muted: Style,
    /// Selected row.
    pub selection: Style,
}

impl Default for Theme {
    fn default() -> Self {
        Self::from_colours(Colours::default())
    }
}

impl Theme {
    /// Styles for the configured colours; unset ones keep the defaults.
    pub fn from_colours(colours: Colours) -> Self {
        let foreground = |colour: Option<Colour>, default: Color| {
            Style::new().fg(colour.map_or(default, to_color))
        };
        Self {
            accent: foreground(colours.accent, Color::Cyan),
            success: foreground(colours.success, Color::Green),
            warning: foreground(colours.warning, Color::Yellow),
            error: foreground(colours.error, Color::Red),
            muted: colours.muted.map_or_else(
                || Style::new().add_modifier(Modifier::DIM),
                |colour| Style::new().fg(to_color(colour)),
            ),
            selection: colours.selection.map_or_else(
                || Style::new().add_modifier(Modifier::REVERSED),
                |colour| Style::new().bg(to_color(colour)),
            ),
        }
    }
}

/// Sets the theme for the whole program; only the first call counts.
pub fn install(theme: Theme) {
    if THEME.set(theme).is_err() {
        log::warn!("the theme was already set");
    }
}

/// The installed theme (the default one if none was).
pub fn theme() -> &'static Theme {
    THEME.get_or_init(Theme::default)
}

/// Theme roles as methods, like ratatui's `Stylize` colours: `"x".accent()`,
/// `"x".bold().muted()`. On a span the role is added to its style.
pub trait Themed<'text>: Sized {
    /// `self` with `style` added.
    fn themed(self, style: Style) -> Span<'text>;

    /// Accent role (titles, keys, headings).
    fn accent(self) -> Span<'text> {
        self.themed(theme().accent)
    }

    /// Muted role (secondary text).
    fn muted(self) -> Span<'text> {
        self.themed(theme().muted)
    }

    /// Error role.
    fn error(self) -> Span<'text> {
        self.themed(theme().error)
    }

    /// Success role.
    fn success(self) -> Span<'text> {
        self.themed(theme().success)
    }

    /// Warning role.
    fn warning(self) -> Span<'text> {
        self.themed(theme().warning)
    }

    /// Selection role.
    fn selected(self) -> Span<'text> {
        self.themed(theme().selection)
    }
}

impl<'text> Themed<'text> for &'text str {
    fn themed(self, style: Style) -> Span<'text> {
        Span::styled(self, style)
    }
}

impl Themed<'static> for String {
    fn themed(self, style: Style) -> Span<'static> {
        Span::styled(self, style)
    }
}

impl<'text> Themed<'text> for Span<'text> {
    fn themed(self, style: Style) -> Span<'text> {
        self.patch_style(style)
    }
}

fn to_color(colour: Colour) -> Color {
    match colour {
        Colour::Reset => Color::Reset,
        Colour::Black => Color::Black,
        Colour::Red => Color::Red,
        Colour::Green => Color::Green,
        Colour::Yellow => Color::Yellow,
        Colour::Blue => Color::Blue,
        Colour::Magenta => Color::Magenta,
        Colour::Cyan => Color::Cyan,
        Colour::Gray => Color::Gray,
        Colour::DarkGray => Color::DarkGray,
        Colour::LightRed => Color::LightRed,
        Colour::LightGreen => Color::LightGreen,
        Colour::LightYellow => Color::LightYellow,
        Colour::LightBlue => Color::LightBlue,
        Colour::LightMagenta => Color::LightMagenta,
        Colour::LightCyan => Color::LightCyan,
        Colour::White => Color::White,
        Colour::Indexed(index) => Color::Indexed(index),
        Colour::Rgb(red, green, blue) => Color::Rgb(red, green, blue),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_theme_matches_the_built_in_look() {
        let theme = Theme::default();
        assert_eq!(theme.accent, Style::new().fg(Color::Cyan));
        assert_eq!(theme.error, Style::new().fg(Color::Red));
        assert_eq!(theme.success, Style::new().fg(Color::Green));
        assert_eq!(theme.warning, Style::new().fg(Color::Yellow));
        assert_eq!(theme.muted, Style::new().add_modifier(Modifier::DIM));
        assert_eq!(
            theme.selection,
            Style::new().add_modifier(Modifier::REVERSED)
        );
    }

    #[test]
    fn test_configured_colours_replace_the_defaults() {
        let theme = Theme::from_colours(Colours {
            accent: Some(Colour::Magenta),
            muted: Some(Colour::DarkGray),
            selection: Some(Colour::Rgb(1, 2, 3)),
            error: Some(Colour::Indexed(196)),
            ..Colours::default()
        });
        assert_eq!(theme.accent, Style::new().fg(Color::Magenta));
        assert_eq!(theme.muted, Style::new().fg(Color::DarkGray));
        assert_eq!(theme.selection, Style::new().bg(Color::Rgb(1, 2, 3)));
        assert_eq!(theme.error, Style::new().fg(Color::Indexed(196)));
        assert_eq!(theme.warning, Style::new().fg(Color::Yellow));
    }

    #[test]
    fn test_every_colour_converts() {
        for (name, color) in [
            ("default", Color::Reset),
            ("black", Color::Black),
            ("red", Color::Red),
            ("green", Color::Green),
            ("yellow", Color::Yellow),
            ("blue", Color::Blue),
            ("magenta", Color::Magenta),
            ("cyan", Color::Cyan),
            ("gray", Color::Gray),
            ("dark-gray", Color::DarkGray),
            ("light-red", Color::LightRed),
            ("light-green", Color::LightGreen),
            ("light-yellow", Color::LightYellow),
            ("light-blue", Color::LightBlue),
            ("light-magenta", Color::LightMagenta),
            ("light-cyan", Color::LightCyan),
            ("white", Color::White),
        ] {
            assert_eq!(to_color(Colour::parse(name).unwrap()), color, "{name}");
        }
    }

    #[test]
    fn test_roles_use_the_installed_theme() {
        assert_eq!("x".accent().style, theme().accent);
        assert_eq!("x".muted().style, theme().muted);
        assert_eq!("x".error().style, theme().error);
        assert_eq!("x".success().style, theme().success);
        assert_eq!(String::from("x").warning().style, theme().warning);
        assert_eq!("x".selected().style, theme().selection);
    }

    #[test]
    fn test_roles_keep_the_span_style() {
        use ratatui::style::Stylize;
        let span = "x".bold().accent();
        assert!(span.style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(span.style.fg, theme().accent.fg);
    }
}
