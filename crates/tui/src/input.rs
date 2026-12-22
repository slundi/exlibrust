//! Single-line text input: editing keys and horizontal scrolling.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Editable line of text with a cursor (counted in characters).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Input {
    value: String,
    cursor: usize,
}

impl Input {
    /// Input holding `value`, cursor at the end.
    pub fn new(value: impl Into<String>) -> Self {
        let value = value.into();
        let cursor = value.chars().count();
        Self { value, cursor }
    }

    /// Current text.
    pub fn value(&self) -> &str {
        &self.value
    }

    /// Replaces the text, cursor at the end.
    pub fn set(&mut self, value: impl Into<String>) {
        *self = Self::new(value);
    }

    /// Applies an editing key; returns whether the text changed.
    ///
    /// Supported: printable characters, Backspace, Delete, ←/→, Home/End,
    /// and the readline shortcuts Ctrl-A/E (start/end), Ctrl-U/K (delete to
    /// start/end) and Ctrl-W (delete the previous word).
    pub fn on_key(&mut self, key: KeyEvent) -> bool {
        // AltGr arrives as Ctrl+Alt on Windows: treat it as a plain character.
        let control = key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT);
        let length = self.value.chars().count();
        match (key.code, control) {
            (KeyCode::Char('a'), true) | (KeyCode::Home, _) => self.cursor = 0,
            (KeyCode::Char('e'), true) | (KeyCode::End, _) => self.cursor = length,
            (KeyCode::Left, _) => self.cursor = self.cursor.saturating_sub(1),
            (KeyCode::Right, _) => self.cursor = (self.cursor + 1).min(length),
            (KeyCode::Char('u'), true) => return self.delete(0, self.cursor),
            (KeyCode::Char('k'), true) => return self.delete(self.cursor, length),
            (KeyCode::Char('w'), true) => return self.delete(self.word_start(), self.cursor),
            (KeyCode::Char(character), false) => {
                let at = self.byte(self.cursor);
                self.value.insert(at, character);
                self.cursor += 1;
                return true;
            }
            (KeyCode::Backspace, _) if self.cursor > 0 => {
                return self.delete(self.cursor - 1, self.cursor);
            }
            (KeyCode::Delete, _) if self.cursor < length => {
                return self.delete(self.cursor, self.cursor + 1);
            }
            _ => {}
        }
        false
    }

    /// The part of the text visible in `width` columns, scrolled so the
    /// cursor stays visible, and the cursor column within it. Characters are
    /// assumed one column wide.
    pub fn visible(&self, width: u16) -> (String, u16) {
        let width = usize::from(width.max(1));
        let start = self.cursor.saturating_sub(width - 1);
        let text = self.value.chars().skip(start).take(width).collect();
        let column = u16::try_from(self.cursor - start).unwrap_or(u16::MAX);
        (text, column)
    }

    /// A click on `column` of the input drawn in `width` columns (as
    /// [`visible`](Self::visible) shows it): the cursor goes to the
    /// character there, or after the last one.
    pub fn click(&mut self, width: u16, column: u16) {
        let width = usize::from(width.max(1));
        let start = self.cursor.saturating_sub(width - 1);
        self.cursor = (start + usize::from(column)).min(self.value.chars().count());
    }

    /// Deletes the characters in `from..to` and puts the cursor at `from`.
    fn delete(&mut self, from: usize, to: usize) -> bool {
        let range = self.byte(from)..self.byte(to);
        let changed = !range.is_empty();
        self.value.replace_range(range, "");
        self.cursor = from;
        changed
    }

    /// Byte offset of the character at index `position`.
    fn byte(&self, position: usize) -> usize {
        self.value
            .char_indices()
            .nth(position)
            .map_or(self.value.len(), |(offset, _)| offset)
    }

    /// Character index where the word before the cursor starts.
    fn word_start(&self) -> usize {
        let before: Vec<char> = self.value.chars().take(self.cursor).collect();
        let mut start = before.len();
        while start > 0 && before[start - 1].is_whitespace() {
            start -= 1;
        }
        while start > 0 && !before[start - 1].is_whitespace() {
            start -= 1;
        }
        start
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(input: &mut Input, code: KeyCode) -> bool {
        input.on_key(KeyEvent::from(code))
    }

    fn control(input: &mut Input, character: char) -> bool {
        input.on_key(KeyEvent::new(
            KeyCode::Char(character),
            KeyModifiers::CONTROL,
        ))
    }

    #[test]
    fn test_typing_inserts_at_cursor() {
        let mut input = Input::new("ac");
        assert!(!press(&mut input, KeyCode::Left));
        assert!(press(&mut input, KeyCode::Char('b')));
        assert_eq!(input.value(), "abc");
        let shifted = KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT);
        assert!(!press(&mut input, KeyCode::End) && input.on_key(shifted));
        assert_eq!(input.value(), "abcD");
        let altgr = KeyEvent::new(
            KeyCode::Char('@'),
            KeyModifiers::CONTROL | KeyModifiers::ALT,
        );
        assert!(input.on_key(altgr));
        assert_eq!(input.value(), "abcD@");
    }

    #[test]
    fn test_deletion_keys() {
        let mut input = Input::new("héllo");
        assert!(press(&mut input, KeyCode::Backspace));
        assert_eq!(input.value(), "héll");
        assert!(
            !press(&mut input, KeyCode::Delete),
            "nothing after the cursor"
        );
        press(&mut input, KeyCode::Home);
        assert!(
            !press(&mut input, KeyCode::Backspace),
            "nothing before the cursor"
        );
        assert!(press(&mut input, KeyCode::Delete));
        assert_eq!(input.value(), "éll");
        press(&mut input, KeyCode::Right);
        assert!(control(&mut input, 'k'));
        assert_eq!(input.value(), "é");
        assert!(control(&mut input, 'u'));
        assert_eq!(input.value(), "");
        assert!(!control(&mut input, 'u'));
    }

    #[test]
    fn test_control_w_deletes_previous_word() {
        let mut input = Input::new("dune frank  ");
        assert!(control(&mut input, 'w'));
        assert_eq!(input.value(), "dune ");
        assert!(control(&mut input, 'w'));
        assert_eq!(input.value(), "");
    }

    #[test]
    fn test_cursor_movement_is_bounded() {
        let mut input = Input::new("ab");
        press(&mut input, KeyCode::Right);
        assert_eq!(input.visible(10), ("ab".to_owned(), 2));
        control(&mut input, 'a');
        press(&mut input, KeyCode::Left);
        assert_eq!(input.visible(10).1, 0);
        control(&mut input, 'e');
        assert_eq!(input.visible(10).1, 2);
        assert!(!press(&mut input, KeyCode::F(1)));
    }

    #[test]
    fn test_visible_scrolls_to_keep_cursor_in_view() {
        let mut input = Input::new("abcdefgh");
        assert_eq!(input.visible(4), ("fgh".to_owned(), 3));
        press(&mut input, KeyCode::Home);
        assert_eq!(input.visible(4), ("abcd".to_owned(), 0));
        assert_eq!(input.visible(0), ("a".to_owned(), 0));
        input.set("xy");
        assert_eq!(input.visible(4), ("xy".to_owned(), 2));
    }

    #[test]
    fn test_click_moves_the_cursor_to_the_character_shown() {
        let mut input = Input::new("abcdefgh");
        // Shown as "fgh" (scrolled to the cursor at the end): "g" is column 1.
        input.click(4, 1);
        assert_eq!(input.visible(4), ("defg".to_owned(), 3), "cursor on g");
        press(&mut input, KeyCode::Char('_'));
        assert_eq!(input.value(), "abcdef_gh");
        // Shown as "ef_g": column 0 is "e".
        input.click(4, 0);
        press(&mut input, KeyCode::Char('X'));
        assert_eq!(input.value(), "abcdXef_gh");
        // Past the end of the text: after the last character.
        let mut short = Input::new("ab");
        short.click(10, 7);
        assert_eq!(short.visible(10).1, 2);
        short.click(10, 0);
        assert_eq!(short.visible(10).1, 0);
    }
}
