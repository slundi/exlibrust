//! Key bindings (`[keys.<screen>]`): key syntax and the position of each
//! binding. Core only checks the key names; which screens and actions exist
//! is up to each front-end, which reports unknown ones with
//! [`KeyBinding::location`].

use std::fmt;

use toml_span::value::{Table, Value, ValueInner};

use super::fields::{Reader, position};
use crate::Result;

/// A key without modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    /// A printable character (`Space` is `Char(' ')`).
    Char(char),
    /// Enter / Return.
    Enter,
    /// Escape.
    Esc,
    /// Tab.
    Tab,
    /// Shift-Tab.
    BackTab,
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// Insert.
    Insert,
    /// Arrow up.
    Up,
    /// Arrow down.
    Down,
    /// Arrow left.
    Left,
    /// Arrow right.
    Right,
    /// Home.
    Home,
    /// End.
    End,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// Function key `F1`…`F24`.
    F(u8),
}

/// Named keys, as written in the configuration (matched ignoring case).
const KEY_NAMES: [(&str, Key); 22] = [
    ("space", Key::Char(' ')),
    ("enter", Key::Enter),
    ("return", Key::Enter),
    ("esc", Key::Esc),
    ("escape", Key::Esc),
    ("tab", Key::Tab),
    ("backtab", Key::BackTab),
    ("backspace", Key::Backspace),
    ("delete", Key::Delete),
    ("del", Key::Delete),
    ("insert", Key::Insert),
    ("ins", Key::Insert),
    ("up", Key::Up),
    ("down", Key::Down),
    ("left", Key::Left),
    ("right", Key::Right),
    ("home", Key::Home),
    ("end", Key::End),
    ("pageup", Key::PageUp),
    ("pgup", Key::PageUp),
    ("pagedown", Key::PageDown),
    ("pgdn", Key::PageDown),
];

/// A key with its modifiers, such as `ctrl-d` or `PageDown`.
///
/// Characters carry their case, so `G` means Shift-g and `shift-g` is
/// normalised to `G`; Shift-Tab is [`Key::BackTab`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyChord {
    /// The key.
    pub key: Key,
    /// Control held.
    pub ctrl: bool,
    /// Alt held.
    pub alt: bool,
    /// Shift held (named keys only).
    pub shift: bool,
}

impl KeyChord {
    /// The key alone.
    #[must_use]
    pub const fn new(key: Key) -> Self {
        Self {
            key,
            ctrl: false,
            alt: false,
            shift: false,
        }
    }

    /// Parses `j`, `G`, `Space`, `PageDown`, `F5`, `ctrl-d`, `alt+Enter`…
    /// Modifiers (`ctrl`, `alt`, `shift`) are joined with `-` or `+`; key
    /// names ignore case, single characters keep it. Returns `None` for
    /// anything else.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::config::{Key, KeyChord};
    ///
    /// let chord = KeyChord::parse("ctrl-d").unwrap();
    /// assert_eq!(chord.key, Key::Char('d'));
    /// assert!(chord.ctrl);
    /// assert_eq!(KeyChord::parse("shift-g"), KeyChord::parse("G"));
    /// assert_eq!(KeyChord::parse("pgdn").unwrap().to_string(), "PageDown");
    /// assert!(KeyChord::parse("ctrl-").is_none());
    /// ```
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut chord = Self::new(Key::Esc);
        let mut rest = text;
        while rest.chars().nth(1).is_some() {
            let Some((modifier, tail)) = split_modifier(rest) else {
                break;
            };
            match modifier {
                "ctrl" => chord.ctrl = true,
                "alt" => chord.alt = true,
                _ => chord.shift = true,
            }
            rest = tail;
        }
        let mut characters = rest.chars();
        chord.key = match (characters.next(), characters.next()) {
            (None, _) => return None,
            (Some(character), None) => Key::Char(character),
            (Some(_), Some(_)) => named_key(rest)?,
        };
        Some(chord.normalised())
    }

    /// Folds Shift into the character (`shift-a` is `A`) and into Tab.
    fn normalised(mut self) -> Self {
        if !self.shift {
            return self;
        }
        match self.key {
            Key::Char(character) => {
                self.key = Key::Char(character.to_uppercase().next().unwrap_or(character));
                self.shift = false;
            }
            Key::Tab | Key::BackTab => {
                self.key = Key::BackTab;
                self.shift = false;
            }
            _ => {}
        }
        self
    }
}

/// `("ctrl", "d")` for `ctrl-d` / `Ctrl+d`.
fn split_modifier(text: &str) -> Option<(&'static str, &str)> {
    ["ctrl", "alt", "shift"].into_iter().find_map(|modifier| {
        let head = text.get(..modifier.len())?;
        let tail = text.get(modifier.len() + 1..)?;
        let separator = text.as_bytes().get(modifier.len())?;
        (head.eq_ignore_ascii_case(modifier)
            && matches!(separator, b'-' | b'+')
            && !tail.is_empty())
        .then_some((modifier, tail))
    })
}

fn named_key(name: &str) -> Option<Key> {
    let lower = name.to_ascii_lowercase();
    if let Some((_, key)) = KEY_NAMES.iter().find(|(known, _)| *known == lower) {
        return Some(*key);
    }
    let number: u8 = lower.strip_prefix('f')?.parse().ok()?;
    (1..=24).contains(&number).then_some(Key::F(number))
}

impl fmt::Display for KeyChord {
    /// Canonical configuration syntax: `ctrl-d`, `PageDown`, `Space`, `G`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (held, name) in [
            (self.ctrl, "ctrl-"),
            (self.alt, "alt-"),
            (self.shift, "shift-"),
        ] {
            if held {
                formatter.write_str(name)?;
            }
        }
        match self.key {
            Key::Char(' ') => formatter.write_str("Space"),
            Key::Char(character) => write!(formatter, "{character}"),
            Key::F(number) => write!(formatter, "F{number}"),
            key => formatter.write_str(match key {
                Key::Enter => "Enter",
                Key::Esc => "Esc",
                Key::Tab => "Tab",
                Key::BackTab => "BackTab",
                Key::Backspace => "Backspace",
                Key::Delete => "Delete",
                Key::Insert => "Insert",
                Key::Up => "Up",
                Key::Down => "Down",
                Key::Left => "Left",
                Key::Right => "Right",
                Key::Home => "Home",
                Key::End => "End",
                Key::PageUp => "PageUp",
                _ => "PageDown",
            }),
        }
    }
}

/// Keys given to an action in `[keys.<context>]`; they replace the
/// action's default keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyBinding {
    /// Table name, e.g. `library` for `[keys.library]`.
    pub context: String,
    /// Action name.
    pub action: String,
    /// Keys, in order (empty: the action is unbound).
    pub keys: Vec<KeyChord>,
    /// `line:column` of the action in the file, for front-end errors.
    pub location: String,
}

/// Reads `[keys.<context>]` tables of `action = "key"` or
/// `action = ["key", …]`, in file order.
pub(super) fn parse_keys(reader: &Reader<'_>, table: &Table<'_>) -> Result<Vec<KeyBinding>> {
    let mut bindings = Vec::new();
    for context in sorted_keys(table) {
        let name = context.name.as_ref();
        let Some(actions) = reader.table(table, name)? else {
            continue;
        };
        for action in sorted_keys(actions) {
            let Some(value) = actions.get(action.name.as_ref()) else {
                continue;
            };
            let label = format!("keys.{name}.{}", action.name);
            let (line, column) = position(reader.content, action.span);
            bindings.push(KeyBinding {
                context: name.to_owned(),
                action: action.name.to_string(),
                keys: chords(reader, &label, value)?,
                location: format!("{line}:{column}"),
            });
        }
    }
    Ok(bindings)
}

/// Keys of `table` in file order (the table itself is sorted by name).
fn sorted_keys<'table>(table: &'table Table<'table>) -> Vec<&'table toml_span::value::Key<'table>> {
    let mut keys: Vec<_> = table.keys().collect();
    keys.sort_by_key(|key| key.span.start);
    keys
}

fn chords(reader: &Reader<'_>, label: &str, value: &Value<'_>) -> Result<Vec<KeyChord>> {
    let chord = |item: &Value<'_>| match item.as_ref() {
        ValueInner::String(text) => KeyChord::parse(text).ok_or_else(|| {
            reader.error(
                item.span,
                &format!("{label}: unknown key \"{text}\" (e.g. \"j\", \"ctrl-d\", \"PageDown\")"),
            )
        }),
        _ => Err(reader.error(
            item.span,
            &format!("{label}: expected a key or a list of keys"),
        )),
    };
    match value.as_ref() {
        ValueInner::Array(items) => items.iter().map(chord).collect(),
        _ => chord(value).map(|single| vec![single]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(text: &str) -> KeyChord {
        KeyChord::parse(text).unwrap_or_else(|| panic!("{text} should parse"))
    }

    #[test]
    fn test_parse_single_characters_keep_their_case() {
        assert_eq!(chord("j"), KeyChord::new(Key::Char('j')));
        assert_eq!(chord("G"), KeyChord::new(Key::Char('G')));
        assert_eq!(chord("-"), KeyChord::new(Key::Char('-')));
        assert_eq!(chord(" "), KeyChord::new(Key::Char(' ')));
        assert_eq!(chord("é"), KeyChord::new(Key::Char('é')));
    }

    #[test]
    fn test_parse_named_keys_ignore_case_and_accept_aliases() {
        assert_eq!(chord("Space"), KeyChord::new(Key::Char(' ')));
        assert_eq!(chord("PAGEDOWN"), chord("pgdn"));
        assert_eq!(chord("Return"), KeyChord::new(Key::Enter));
        assert_eq!(chord("escape"), KeyChord::new(Key::Esc));
        assert_eq!(chord("del"), KeyChord::new(Key::Delete));
        assert_eq!(chord("F12"), KeyChord::new(Key::F(12)));
        assert!(KeyChord::parse("F0").is_none());
        assert!(KeyChord::parse("F25").is_none());
        assert!(KeyChord::parse("fx").is_none());
        assert!(KeyChord::parse("jk").is_none());
        assert!(KeyChord::parse("").is_none());
    }

    #[test]
    fn test_parse_modifiers() {
        let control = chord("ctrl-d");
        assert!(control.ctrl && !control.alt && !control.shift);
        assert_eq!(control.key, Key::Char('d'));
        assert_eq!(chord("Ctrl+Alt+Enter").to_string(), "ctrl-alt-Enter");
        assert_eq!(chord("ctrl--"), chord("ctrl+-"));
        assert_eq!(chord("ctrl--").key, Key::Char('-'));
        assert!(KeyChord::parse("ctrl-").is_none());
        assert!(KeyChord::parse("ctrl-nope").is_none());
    }

    #[test]
    fn test_shift_is_folded_into_characters_and_tab() {
        assert_eq!(chord("shift-g"), chord("G"));
        assert_eq!(chord("shift-Tab"), KeyChord::new(Key::BackTab));
        assert_eq!(chord("shift-backtab"), KeyChord::new(Key::BackTab));
        let shifted = chord("shift-Up");
        assert!(shifted.shift);
        assert_eq!(shifted.to_string(), "shift-Up");
    }

    #[test]
    fn test_display_round_trips() {
        for text in [
            "j",
            "Space",
            "Enter",
            "Esc",
            "Tab",
            "BackTab",
            "Backspace",
            "Delete",
            "Insert",
            "Up",
            "Down",
            "Left",
            "Right",
            "Home",
            "End",
            "PageUp",
            "PageDown",
            "F5",
            "ctrl-u",
            "alt-x",
            "shift-End",
        ] {
            assert_eq!(chord(text).to_string(), text);
        }
    }
}
