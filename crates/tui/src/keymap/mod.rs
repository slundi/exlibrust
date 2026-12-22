//! Configurable key bindings (`[keys.library]`, `[keys.epub]`,
//! `[keys.comic]`).
//!
//! Each screen has an action enum with default keys. A binding from the
//! configuration replaces the default keys of its action and takes its keys
//! away from the other actions. Dialogs, lists and text fields keep fixed
//! keys (Enter, Esc, arrows, `j` `k`), as do Esc (back) and Ctrl-c (quit).

use exlibrust_core::config::{Key, KeyBinding, KeyChord};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// An action of one screen.
pub trait Action: Copy + Eq + 'static {
    /// Table name in `[keys.<context>]`.
    const CONTEXT: &'static str;
    /// Every action, in documentation order.
    const ALL: &'static [Self];
    /// Name in the configuration.
    fn name(self) -> &'static str;
    /// Default keys, in configuration syntax.
    fn default_keys(self) -> &'static [&'static str];
}

mod actions;
mod help;

pub use self::{
    actions::{ComicAction, EpubAction, LibraryAction},
    help::{COMIC_HELP, EPUB_HELP, LIBRARY_HELP, help_lines, hints},
};

/// Keys of one screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bindings<A> {
    /// Key → action, grouped by action in definition order.
    entries: Vec<(KeyChord, A)>,
}

impl<A: Action> Default for Bindings<A> {
    fn default() -> Self {
        let entries = A::ALL
            .iter()
            .flat_map(|action| {
                action.default_keys().iter().filter_map(move |text| {
                    let chord = KeyChord::parse(text);
                    if chord.is_none() {
                        log::error!("invalid default key {text:?} for {}", action.name());
                    }
                    chord.map(|chord| (chord, *action))
                })
            })
            .collect();
        Self { entries }
    }
}

impl<A: Action> Bindings<A> {
    /// The action bound to `event`, if any.
    pub fn action(&self, event: KeyEvent) -> Option<A> {
        let chord = chord(event)?;
        self.entries
            .iter()
            .find(|(key, _)| *key == chord)
            .map(|(_, action)| *action)
    }

    /// Keys of `action`, as shown on screen (`j ↓`); empty when unbound.
    pub fn label(&self, action: A) -> String {
        self.keys(action).map(label).collect::<Vec<_>>().join(" ")
    }

    /// The first key of `action` as shown on screen, if bound.
    pub fn first(&self, action: A) -> Option<String> {
        self.keys(action).next().map(label)
    }

    fn keys(&self, action: A) -> impl Iterator<Item = KeyChord> + '_ {
        self.entries
            .iter()
            .filter(move |(_, bound)| *bound == action)
            .map(|(key, _)| *key)
    }

    /// Applies user bindings: each replaces its action's keys, which other
    /// actions lose. Two user actions cannot share a key.
    fn apply(&mut self, overrides: &[(A, &KeyBinding)]) -> Result<(), String> {
        for (index, (action, binding)) in overrides.iter().enumerate() {
            for key in &binding.keys {
                if let Some((other, _)) = overrides[..index]
                    .iter()
                    .find(|(_, earlier)| earlier.keys.contains(key))
                {
                    return Err(format!(
                        "{}: keys.{}.{}: \"{key}\" is already bound to {}",
                        binding.location,
                        A::CONTEXT,
                        action.name(),
                        other.name()
                    ));
                }
            }
        }
        self.entries.retain(|(key, action)| {
            overrides
                .iter()
                .all(|(overridden, binding)| overridden != action && !binding.keys.contains(key))
        });
        for (action, binding) in overrides {
            self.entries
                .extend(binding.keys.iter().map(|key| (*key, *action)));
        }
        Ok(())
    }
}

/// Keys of every screen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keymap {
    /// Library screen.
    pub library: Bindings<LibraryAction>,
    /// EPUB reader.
    pub epub: Bindings<EpubAction>,
    /// Comic reader.
    pub comic: Bindings<ComicAction>,
}

impl Keymap {
    /// The default keys changed by the configured bindings.
    ///
    /// # Errors
    ///
    /// `line:column: message` for an unknown screen or action, or a key given
    /// to two actions of the same screen.
    pub fn from_bindings(bindings: &[KeyBinding]) -> Result<Self, String> {
        let mut keymap = Self::default();
        let mut library = Vec::new();
        let mut epub = Vec::new();
        let mut comic = Vec::new();
        for binding in bindings {
            match binding.context.as_str() {
                "library" => library.push((find_action(binding)?, binding)),
                "epub" => epub.push((find_action(binding)?, binding)),
                "comic" => comic.push((find_action(binding)?, binding)),
                other => {
                    return Err(format!(
                        "{}: keys.{other}: unknown screen (expected library, epub or comic)",
                        binding.location
                    ));
                }
            }
        }
        keymap.library.apply(&library)?;
        keymap.epub.apply(&epub)?;
        keymap.comic.apply(&comic)?;
        Ok(keymap)
    }
}

fn find_action<A: Action>(binding: &KeyBinding) -> Result<A, String> {
    A::ALL
        .iter()
        .find(|action| action.name() == binding.action)
        .copied()
        .ok_or_else(|| {
            let names: Vec<_> = A::ALL.iter().map(|action| action.name()).collect();
            format!(
                "{}: keys.{}.{}: unknown action (expected one of: {})",
                binding.location,
                A::CONTEXT,
                binding.action,
                names.join(", ")
            )
        })
}

/// The chord of a terminal key event; `None` for keys that cannot be bound.
pub fn chord(event: KeyEvent) -> Option<KeyChord> {
    let key = match event.code {
        KeyCode::Char(character) => Key::Char(character),
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => Key::BackTab,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Delete => Key::Delete,
        KeyCode::Insert => Key::Insert,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::F(number) => Key::F(number),
        _ => return None,
    };
    let modifiers = event.modifiers;
    Some(KeyChord {
        key,
        ctrl: modifiers.contains(KeyModifiers::CONTROL),
        alt: modifiers.contains(KeyModifiers::ALT),
        // Characters already carry Shift (`G`), as does BackTab.
        shift: modifiers.contains(KeyModifiers::SHIFT)
            && !matches!(key, Key::Char(_) | Key::BackTab),
    })
}

/// A key as shown on screen: `j`, `^d`, `PgDn`, `↓`.
pub fn label(chord: KeyChord) -> String {
    let mut text = String::new();
    if chord.ctrl {
        text.push('^');
    }
    if chord.alt {
        text.push_str("M-");
    }
    if chord.shift {
        text.push_str("S-");
    }
    match chord.key {
        Key::Char(' ') => text.push_str("Space"),
        Key::Char(character) => text.push(character),
        Key::Enter => text.push_str("Enter"),
        Key::Esc => text.push_str("Esc"),
        Key::Tab => text.push_str("Tab"),
        Key::BackTab => text.push_str("S-Tab"),
        Key::Backspace => text.push('⌫'),
        Key::Delete => text.push_str("Del"),
        Key::Insert => text.push_str("Ins"),
        Key::Up => text.push('↑'),
        Key::Down => text.push('↓'),
        Key::Left => text.push('←'),
        Key::Right => text.push('→'),
        Key::Home => text.push_str("Home"),
        Key::End => text.push_str("End"),
        Key::PageUp => text.push_str("PgUp"),
        Key::PageDown => text.push_str("PgDn"),
        Key::F(number) => text.push_str(&format!("F{number}")),
    }
    text
}

/// The key event of a single key shown by [`label`] (`y`, `^r`, `Enter`,
/// `S-Tab`), so a clicked hint presses it; `None` for anything else, such
/// as hints naming several keys (`j k`).
pub fn key_of_label(text: &str) -> Option<KeyEvent> {
    let mut modifiers = KeyModifiers::NONE;
    let mut rest = text;
    if let Some(stripped) = rest.strip_prefix('^').filter(|tail| !tail.is_empty()) {
        modifiers |= KeyModifiers::CONTROL;
        rest = stripped;
    }
    if let Some(stripped) = rest.strip_prefix("M-").filter(|tail| !tail.is_empty()) {
        modifiers |= KeyModifiers::ALT;
        rest = stripped;
    }
    if rest == "S-Tab" {
        return Some(KeyEvent::new(
            KeyCode::BackTab,
            modifiers | KeyModifiers::SHIFT,
        ));
    }
    if let Some(stripped) = rest.strip_prefix("S-").filter(|tail| !tail.is_empty()) {
        modifiers |= KeyModifiers::SHIFT;
        rest = stripped;
    }
    let code = match rest {
        "Space" => KeyCode::Char(' '),
        "Enter" => KeyCode::Enter,
        "Esc" => KeyCode::Esc,
        "Tab" => KeyCode::Tab,
        "⌫" => KeyCode::Backspace,
        "Del" => KeyCode::Delete,
        "Ins" => KeyCode::Insert,
        "↑" => KeyCode::Up,
        "↓" => KeyCode::Down,
        "←" => KeyCode::Left,
        "→" => KeyCode::Right,
        "Home" => KeyCode::Home,
        "End" => KeyCode::End,
        "PgUp" => KeyCode::PageUp,
        "PgDn" => KeyCode::PageDown,
        _ => {
            let mut characters = rest.chars();
            match (characters.next(), characters.next()) {
                (Some(character), None) if !character.is_whitespace() => KeyCode::Char(character),
                _ => match rest.strip_prefix('F').map(str::parse::<u8>) {
                    Some(Ok(number)) => KeyCode::F(number),
                    _ => return None,
                },
            }
        }
    };
    Some(KeyEvent::new(code, modifiers))
}

#[cfg(test)]
mod tests;
