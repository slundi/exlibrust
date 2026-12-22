//! Mouse on the library screen: what the last render drew where (the
//! targets a click lands on), double clicks, and key hints that work as
//! buttons. Rendering records the targets, so clicks follow the layout
//! actually drawn without computing it twice.

use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

use exlibrust_core::SortKey;
use ratatui::{
    crossterm::event::KeyEvent,
    layout::{Position, Rect},
    text::Span,
};

use crate::keymap::key_of_label;

/// Two clicks on the same cell within this delay make a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// What a click lands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A row of the book table.
    Book(usize),
    /// A column heading of the book table: sorts by that column.
    Sort(SortKey),
    /// A row of the main list of the open popup: candidates, duplicate
    /// groups, readers, books on a reader, images, path completions.
    Row(usize),
    /// A row of the second list of the open popup (copies of a duplicate
    /// group).
    Item(usize),
    /// A field of an edit form (its text, after the label).
    Field(usize),
    /// The text of the search line or of the import dialog.
    Input,
    /// A key hint, or a line naming its key: a click presses the key.
    Key(KeyEvent),
}

/// A click on a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Click {
    /// What was clicked.
    pub target: Target,
    /// Column of the click within the target's area.
    pub column: u16,
    /// Width of the target's area.
    pub width: u16,
    /// The second click on the same cell in a short time.
    pub double: bool,
}

/// Targets of the last render with their areas. Popups are drawn after the
/// screen under them, so the target added last wins.
#[derive(Debug, Default)]
pub struct Hits(RefCell<Vec<(Rect, Target)>>);

impl Hits {
    /// Forgets the targets of the previous render.
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }

    /// Records `target` drawn in `area`.
    pub fn add(&self, area: Rect, target: Target) {
        if !area.is_empty() {
            self.0.borrow_mut().push((area, target));
        }
    }

    /// Records a list drawn from the top of `area`, one item per line:
    /// items `first..count`, as many as fit.
    pub fn rows(&self, area: Rect, first: usize, count: usize, target: impl Fn(usize) -> Target) {
        for (line, index) in (area.y..area.bottom()).zip(first..count) {
            self.add(Rect::new(area.x, line, area.width, 1), target(index));
        }
    }

    /// Records the key hints drawn by
    /// [`key_hints`](crate::app::view::key_hints) on the first line of
    /// `area`: each hint naming a single key becomes a button pressing it.
    pub fn hints<K: AsRef<str>>(&self, area: Rect, keys: &[(K, &str)]) {
        let width = |text: &str| u16::try_from(Span::from(text).width()).unwrap_or(u16::MAX);
        // `key_hints` starts with a space, then "key action  " per hint.
        let mut x = area.x.saturating_add(1);
        for (key, action) in keys {
            let key = key.as_ref();
            let hint = width(key).saturating_add(1).saturating_add(width(action));
            let start = x.min(area.right());
            let end = x.saturating_add(hint).min(area.right());
            if let Some(event) = key_of_label(key) {
                self.add(Rect::new(start, area.y, end - start, 1), Target::Key(event));
            }
            x = x.saturating_add(hint).saturating_add(2);
        }
    }

    /// The click on cell (`column`, `row`), if a target is there.
    pub fn at(&self, column: u16, row: u16, double: bool) -> Option<Click> {
        let cell = Position::new(column, row);
        self.0
            .borrow()
            .iter()
            .rev()
            .find(|(area, _)| area.contains(cell))
            .map(|(area, target)| Click {
                target: *target,
                column: column - area.x,
                width: area.width,
                double,
            })
    }
}

/// Tells double clicks from single ones.
#[derive(Debug, Default)]
pub struct Clicks {
    /// Time and cell of the last single click.
    last: Option<(Instant, Position)>,
}

impl Clicks {
    /// Records a click on cell (`column`, `row`); `true` when it is the
    /// second on that cell in a short time (a third click starts anew).
    pub fn press(&mut self, column: u16, row: u16) -> bool {
        let now = Instant::now();
        let cell = Position::new(column, row);
        let double = self.last.is_some_and(|(time, previous)| {
            previous == cell && now.duration_since(time) <= DOUBLE_CLICK
        });
        self.last = (!double).then_some((now, cell));
        double
    }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    use super::*;

    #[test]
    fn test_later_targets_cover_earlier_ones() {
        let hits = Hits::default();
        hits.add(Rect::new(0, 0, 20, 10), Target::Book(0));
        hits.add(Rect::new(5, 2, 4, 1), Target::Row(3));
        hits.add(Rect::new(0, 0, 0, 5), Target::Row(9));
        let click = hits.at(6, 2, true).unwrap();
        assert_eq!(
            click,
            Click {
                target: Target::Row(3),
                column: 1,
                width: 4,
                double: true,
            }
        );
        assert_eq!(hits.at(0, 0, false).unwrap().target, Target::Book(0));
        assert!(hits.at(20, 0, false).is_none());
        hits.clear();
        assert!(hits.at(6, 2, false).is_none());
    }

    #[test]
    fn test_rows_stop_at_the_area_or_the_items() {
        let hits = Hits::default();
        hits.rows(Rect::new(2, 1, 10, 3), 4, 6, Target::Row);
        let targets: Vec<_> = (0..6)
            .map(|row| hits.at(2, row, false).map(|click| click.target))
            .collect();
        assert_eq!(
            targets,
            [
                None,
                Some(Target::Row(4)),
                Some(Target::Row(5)),
                None,
                None,
                None
            ]
        );
    }

    #[test]
    fn test_hints_are_buttons_for_single_keys() {
        let hits = Hits::default();
        // " Enter send  j k move  ^r copy  "
        let keys = [("Enter", "send"), ("j k", "move"), ("^r", "copy")];
        hits.hints(Rect::new(0, 5, 26, 1), &keys);
        let target = |column| hits.at(column, 5, false).map(|click| click.target);
        assert_eq!(target(0), None, "leading space");
        assert_eq!(target(1), Some(Target::Key(KeyEvent::from(KeyCode::Enter))));
        assert_eq!(
            target(10),
            Some(Target::Key(KeyEvent::from(KeyCode::Enter)))
        );
        assert_eq!(target(11), None, "between hints");
        assert_eq!(target(14), None, "several keys");
        let control_r = Target::Key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
        assert_eq!(target(23), Some(control_r));
        assert_eq!(target(25), Some(control_r), "cut at the area's edge");
        assert_eq!(target(26), None);
    }

    #[test]
    fn test_second_click_on_the_same_cell_is_double() {
        let mut clicks = Clicks::default();
        assert!(!clicks.press(3, 4));
        assert!(clicks.press(3, 4));
        assert!(!clicks.press(3, 4), "a third click starts anew");
        assert!(!clicks.press(5, 4), "another cell");
        let Some((time, cell)) = clicks.last else {
            panic!("the click on (5, 4) is kept");
        };
        if let Some(earlier) = time.checked_sub(DOUBLE_CLICK * 2) {
            clicks.last = Some((earlier, cell));
            assert!(!clicks.press(5, 4), "too late");
        }
    }
}
