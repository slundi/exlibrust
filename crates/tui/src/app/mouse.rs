//! Mouse on the library screen and its popups: a click acts on what the
//! last render drew there (a book, a column heading, a list row, a form
//! field, a text input, a key hint), a double click opens or applies, the
//! wheel scrolls the list in view.

use exlibrust_core::SortKey;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};

use super::{App, Mode};
use crate::{
    completion,
    keymap::LibraryAction,
    mouse::{Click, Target},
};

/// Books moved by one step of the wheel.
const WHEEL_ROWS: isize = 3;

impl App {
    /// Handles a mouse event outside the reader.
    pub(super) fn on_mouse(&mut self, mouse: MouseEvent) {
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let double = self.clicks.press(mouse.column, mouse.row);
                let click = self.hits.at(mouse.column, mouse.row, double);
                self.on_click(click);
            }
            MouseEventKind::ScrollDown => self.on_wheel(true),
            MouseEventKind::ScrollUp => self.on_wheel(false),
            _ => {}
        }
    }

    /// The wheel moves through the list in view, like ↓ and ↑.
    fn on_wheel(&mut self, down: bool) {
        let key = KeyEvent::from(if down { KeyCode::Down } else { KeyCode::Up });
        match &self.mode {
            Mode::Browse | Mode::Search(_) => {
                self.move_selection(if down { WHEEL_ROWS } else { -WHEEL_ROWS });
            }
            Mode::Fetch(_) | Mode::Duplicates(_) | Mode::Devices(_) | Mode::Rename(_) => {
                self.on_key_event(key);
            }
            // In the send dialog ↓ changes the reader: only the image list
            // scrolls.
            Mode::Send(dialog) if dialog.choosing_images() => self.on_key_event(key),
            _ => {}
        }
    }

    fn on_click(&mut self, click: Option<Click>) {
        if matches!(self.mode, Mode::Help) {
            // As any key: a click anywhere closes the help.
            self.mode = Mode::Browse;
            return;
        }
        let Some(click) = click else {
            return;
        };
        match (&mut self.mode, click.target) {
            (_, Target::Key(key)) => self.on_key_event(key),
            (Mode::Browse | Mode::Search(_), Target::Book(index)) => {
                self.select(index);
                if click.double {
                    self.on_library_action(LibraryAction::Open);
                }
            }
            (Mode::Browse | Mode::Search(_), Target::Sort(key)) => self.sort_by(key),
            (Mode::Search(input), Target::Input) | (Mode::Import { input, .. }, Target::Input) => {
                input.click(click.width, click.column);
            }
            (Mode::Rename(dialog), Target::Input) => {
                dialog.click_folder(click.width, click.column);
            }
            (Mode::Import { input, candidates }, Target::Row(index)) => {
                if let Some(name) = candidates.get(index) {
                    input.set(completion::choose(input.value(), name));
                    candidates.clear();
                }
            }
            (Mode::Edit(form), Target::Field(field)) => {
                form.click(field, click.width, click.column);
            }
            (Mode::BulkEdit(form), Target::Field(field)) => {
                form.click(field, click.width, click.column);
            }
            (Mode::Fetch(_), Target::Row(index)) => self.on_fetch_click(index, click.double),
            (Mode::Duplicates(_), Target::Row(index)) => self.on_group_click(index),
            (Mode::Duplicates(_), Target::Item(index)) => {
                self.on_copy_click(index, click.double);
            }
            (Mode::Send(_), Target::Row(index)) => self.on_send_click(index, &click),
            (Mode::Devices(panel), Target::Row(index)) => {
                let count = panel.copies.as_ref().map_or(0, Vec::len);
                if index < count {
                    panel.selected = index;
                }
            }
            _ => {}
        }
    }

    /// A click on a column heading: sorts by it, or reverses the order when
    /// already sorted by it.
    fn sort_by(&mut self, key: SortKey) {
        if self.query.sort == key {
            self.query.descending = !self.query.descending;
        } else {
            self.query.sort = key;
            self.query.descending = false;
        }
        self.reload();
    }
}
