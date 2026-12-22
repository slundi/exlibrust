//! Field rows shared by the edit forms: their layout in the popup, the
//! click targets they record, and where a click puts the focus and cursor.

use std::rc::Rc;

use ratatui::layout::{Constraint, Layout, Margin, Rect};

use crate::{
    form::LABEL_WIDTH,
    input::Input,
    mouse::{Hits, Target},
};

/// Rows of `count` fields, a blank line and the footer, inside the border
/// of a form popup drawn in `area`.
pub(crate) fn rows(area: Rect, count: usize) -> Rc<[Rect]> {
    let mut constraints = vec![Constraint::Length(1); count];
    constraints.extend([Constraint::Length(1), Constraint::Length(1)]);
    Layout::vertical(constraints).split(area.inner(Margin::new(1, 1)))
}

/// Records the rows of the `count` fields of a form popup drawn in `area`.
pub(crate) fn targets(area: Rect, count: usize, hits: &Hits) {
    let rows = rows(area, count);
    for (field, row) in rows.iter().take(count).copied().enumerate() {
        hits.add(row, Target::Field(field));
    }
}

/// A click on the row of `field`, drawn `width` columns wide, at `column`:
/// focuses the field and, on its text (after the label), moves the cursor
/// there.
pub(crate) fn click(
    inputs: &mut [Input],
    focus: &mut usize,
    field: usize,
    width: u16,
    column: u16,
) {
    let Some(input) = inputs.get_mut(field) else {
        return;
    };
    *focus = field;
    if let Some(column) = column.checked_sub(LABEL_WIDTH) {
        input.click(width.saturating_sub(LABEL_WIDTH), column);
    }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::{KeyCode, KeyEvent};

    use super::*;

    #[test]
    fn test_rows_are_inside_the_border_with_the_footer_below() {
        let rows = rows(Rect::new(10, 5, 40, 8), 2);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0], Rect::new(11, 6, 38, 1));
        assert_eq!(rows[1].y, 7);
        assert_eq!(rows[3].y, 9, "footer after a blank line");
    }

    #[test]
    fn test_targets_cover_the_fields_only() {
        let hits = Hits::default();
        targets(Rect::new(0, 0, 40, 8), 2, &hits);
        let target = |row| hits.at(5, row, false).map(|click| click.target);
        assert_eq!(target(0), None, "border");
        assert_eq!(target(1), Some(Target::Field(0)));
        assert_eq!(target(2), Some(Target::Field(1)));
        assert_eq!(target(4), None, "footer");
    }

    #[test]
    fn test_click_focuses_and_moves_the_cursor_on_the_text() {
        let mut inputs = vec![Input::new("Dune"), Input::new("Ace")];
        let mut focus = 0;
        // On the label: focus only, the cursor stays at the end.
        click(&mut inputs, &mut focus, 1, 40, 2);
        assert_eq!(focus, 1);
        inputs[1].on_key(KeyEvent::from(KeyCode::Char('!')));
        assert_eq!(inputs[1].value(), "Ace!");
        // On the text: the cursor before the clicked character.
        click(&mut inputs, &mut focus, 0, 40, LABEL_WIDTH + 2);
        assert_eq!(focus, 0);
        inputs[0].on_key(KeyEvent::from(KeyCode::Char('-')));
        assert_eq!(inputs[0].value(), "Du-ne");
        click(&mut inputs, &mut focus, 7, 40, 0);
        assert_eq!(focus, 0, "no such field");
    }
}
