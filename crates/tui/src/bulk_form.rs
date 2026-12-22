//! Bulk edit form: the fields shared by many books, each kept, set or
//! cleared on all of them.

use exlibrust_core::{Book, BookId, BulkEdit, library::Edit};
use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::{Position, Rect},
    style::Stylize,
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
};

use crate::{
    fields,
    form::{LABEL_WIDTH, LIST_SEPARATOR, parse_number, parse_year},
    input::Input,
    mouse::Hits,
    theme::Themed,
};

/// Input indices, in display order.
mod index {
    pub const AUTHORS: usize = 0;
    pub const SERIES: usize = 1;
    pub const NUMBER: usize = 2;
    pub const LANGUAGE: usize = 3;
    pub const PUBLISHER: usize = 4;
    pub const YEAR: usize = 5;
    pub const TAGS: usize = 6;
    pub const ADD_TAGS: usize = 7;
    pub const REMOVE_TAGS: usize = 8;
}

/// Field labels, in display order.
const FIELDS: [&str; 9] = [
    "Authors",
    "Series",
    "Number from",
    "Language",
    "Publisher",
    "Year",
    "Tags",
    "Add tags",
    "Remove tags",
];

/// What the form asks the application to do after a key.
#[derive(Debug, PartialEq)]
pub enum BulkAction {
    /// Keep editing.
    Continue,
    /// Close without saving.
    Cancel,
    /// Apply `edit` to `ids`, in this order.
    Save {
        /// Edited books, in the order used to renumber them.
        ids: Vec<BookId>,
        /// The change.
        edit: Box<BulkEdit>,
    },
}

/// State of the bulk edit form.
#[derive(Debug)]
pub struct BulkForm {
    ids: Vec<BookId>,
    /// Value every book shares for each field (`None`: they differ). The
    /// input starts with it; an untouched field is kept.
    initial: Vec<Option<String>>,
    inputs: Vec<Input>,
    /// Fields emptied on every book with Ctrl-D.
    cleared: Vec<bool>,
    focus: usize,
    error: Option<String>,
}

impl BulkForm {
    /// Form for `books` (in the order used to renumber them), pre-filled
    /// with the values they all share.
    pub fn new(books: &[Book]) -> Self {
        let separator = format!("{LIST_SEPARATOR} ");
        let text = |value: &Option<String>| value.clone().unwrap_or_default();
        let initial = vec![
            common(books, |book| book.metadata.authors.join(&separator)),
            common(books, |book| text(&book.metadata.series)),
            Some(String::new()),
            common(books, |book| text(&book.metadata.language)),
            common(books, |book| text(&book.metadata.publisher)),
            common(books, |book| {
                book.metadata
                    .year
                    .map(|year| year.to_string())
                    .unwrap_or_default()
            }),
            common(books, |book| book.metadata.tags.join(&separator)),
            Some(String::new()),
            Some(String::new()),
        ];
        Self {
            ids: books.iter().map(|book| book.id).collect(),
            inputs: initial
                .iter()
                .map(|value| Input::new(value.clone().unwrap_or_default()))
                .collect(),
            cleared: vec![false; initial.len()],
            initial,
            focus: 0,
            error: None,
        }
    }

    /// Handles a key: Tab/↓ and Shift-Tab/↑ move between fields, Ctrl-D
    /// clears the focused field on every book (again: undo), Enter saves,
    /// Esc cancels, anything else edits the focused field.
    pub fn on_key(&mut self, key: KeyEvent) -> BulkAction {
        let count = self.inputs.len();
        match key.code {
            KeyCode::Esc => return BulkAction::Cancel,
            KeyCode::Enter => match self.edit() {
                Ok(edit) => {
                    return BulkAction::Save {
                        ids: self.ids.clone(),
                        edit: Box::new(edit),
                    };
                }
                Err(message) => self.error = Some(message),
            },
            KeyCode::Tab | KeyCode::Down => self.focus = (self.focus + 1) % count,
            KeyCode::BackTab | KeyCode::Up => self.focus = (self.focus + count - 1) % count,
            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.toggle_cleared();
            }
            _ => {
                if self.inputs[self.focus].on_key(key) {
                    self.cleared[self.focus] = false;
                    self.error = None;
                }
            }
        }
        BulkAction::Continue
    }

    fn toggle_cleared(&mut self) {
        let field = self.focus;
        if !clearable(field) {
            self.inputs[field].set("");
        } else if self.cleared[field] {
            self.cleared[field] = false;
            self.inputs[field].set(self.initial[field].clone().unwrap_or_default());
        } else {
            self.cleared[field] = true;
            self.inputs[field].set("");
        }
        self.error = None;
    }

    /// The edit described by the inputs.
    ///
    /// # Errors
    ///
    /// A message for an invalid number or year.
    pub fn edit(&self) -> Result<BulkEdit, String> {
        let list = |value: &str| -> Vec<String> {
            value
                .split(LIST_SEPARATOR)
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_owned)
                .collect()
        };
        let text = |field: usize| map(self.field(field), str::to_owned);
        let year = match self.field(index::YEAR) {
            Edit::Set(value) => match parse_year(value)? {
                Some(year) => Edit::Set(year),
                None => Edit::Clear,
            },
            Edit::Clear => Edit::Clear,
            Edit::Keep => Edit::Keep,
        };
        Ok(BulkEdit {
            authors: map(self.field(index::AUTHORS), list),
            series: text(index::SERIES),
            renumber_from: parse_number(self.inputs[index::NUMBER].value().trim())
                .map_err(|message| message.replacen("Number", "Number from", 1))?,
            language: text(index::LANGUAGE),
            publisher: text(index::PUBLISHER),
            year,
            tags: map(self.field(index::TAGS), list),
            remove_tags: list(self.inputs[index::REMOVE_TAGS].value()),
            add_tags: list(self.inputs[index::ADD_TAGS].value()),
        })
    }

    /// What the input of `field` does: untouched keeps, blank clears.
    fn field(&self, field: usize) -> Edit<&str> {
        let value = self.inputs[field].value();
        if self.cleared[field] {
            Edit::Clear
        } else if value == self.initial[field].as_deref().unwrap_or_default() {
            Edit::Keep
        } else if value.trim().is_empty() {
            Edit::Clear
        } else {
            Edit::Set(value.trim())
        }
    }

    /// A click on the row of `field`, drawn `width` columns wide, at
    /// `column`: focuses the field and, on its text, moves the cursor there.
    pub fn click(&mut self, field: usize, width: u16, column: u16) {
        fields::click(&mut self.inputs, &mut self.focus, field, width, column);
    }

    /// Records the rows of the fields of the form drawn in `area`: a click
    /// on one focuses it ([`click`](Self::click)).
    pub fn targets(&self, area: Rect, hits: &Hits) {
        fields::targets(area, self.inputs.len(), hits);
    }

    /// Renders the form as a popup in `area` and places the cursor.
    pub fn render(&self, frame: &mut Frame, area: Rect) {
        frame.render_widget(Clear, area);
        let title = format!(" Edit {} books ", self.ids.len());
        let block = Block::bordered().title(title.bold().accent());
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let rows = fields::rows(area, self.inputs.len());
        let input_width = inner.width.saturating_sub(LABEL_WIDTH);
        for (field, (label, input)) in FIELDS.iter().zip(&self.inputs).enumerate() {
            let focused = field == self.focus;
            let label = format!(" {label:<width$}", width = usize::from(LABEL_WIDTH - 1));
            let label = if focused {
                label.bold().accent()
            } else {
                Span::from(label).muted()
            };
            let value = if input.value().is_empty() {
                self.placeholder(field)
            } else {
                Span::from(input.visible(input_width).0)
            };
            frame.render_widget(Paragraph::new(Line::from(vec![label, value])), rows[field]);
            if focused {
                let column = input.visible(input_width).1;
                let row = rows[field];
                frame.set_cursor_position(Position::new(row.x + LABEL_WIDTH + column, row.y));
            }
        }
        let footer = match &self.error {
            Some(message) => Line::from(message.as_str().error()),
            None => Line::from(
                format!(
                    "untouched: kept · ^d clears on every book · lists separated by \"{LIST_SEPARATOR}\""
                )
                .muted(),
            ),
        };
        frame.render_widget(Paragraph::new(footer), rows[self.inputs.len() + 1]);
    }

    /// Grey text shown in an empty input.
    fn placeholder(&self, field: usize) -> Span<'static> {
        match self.field(field) {
            Edit::Clear => "cleared on every book".warning(),
            Edit::Set(_) => Span::default(),
            Edit::Keep => match field {
                index::NUMBER => "kept (a number renumbers the books in order)".muted(),
                _ if self.initial[field].is_none() => "various, kept".muted(),
                _ => Span::default(),
            },
        }
    }

    /// Height of the popup needed to show every field.
    pub fn height(&self) -> u16 {
        u16::try_from(self.inputs.len()).unwrap_or(u16::MAX) + 4
    }
}

/// The value of `value` shared by every book, `None` if they differ.
fn common(books: &[Book], value: impl Fn(&Book) -> String) -> Option<String> {
    let mut values = books.iter().map(value);
    let first = values.next().unwrap_or_default();
    values.all(|other| other == first).then_some(first)
}

/// Converts the value of a set field.
fn map<T, U>(edit: Edit<T>, convert: impl FnOnce(T) -> U) -> Edit<U> {
    match edit {
        Edit::Keep => Edit::Keep,
        Edit::Set(value) => Edit::Set(convert(value)),
        Edit::Clear => Edit::Clear,
    }
}

/// Fields that hold a value on the books (not the number or the tag
/// changes), so they can be cleared.
const fn clearable(field: usize) -> bool {
    !matches!(field, index::NUMBER | index::ADD_TAGS | index::REMOVE_TAGS)
}

#[cfg(test)]
mod tests {
    use exlibrust_core::{BookMetadata, FieldSet, MediaKind};
    use ratatui::{Terminal, backend::TestBackend};

    use super::*;

    fn book(id: i64, series: &str, year: Option<i32>) -> Book {
        Book {
            id: BookId(id),
            metadata: BookMetadata {
                title: Some(format!("Volume {id}")),
                authors: vec!["Kentaro Miura".into()],
                series: Some(series.into()),
                series_index: Some(1.0),
                language: Some("en".into()),
                year,
                tags: vec!["manga".into(), "dark".into()],
                ..BookMetadata::default()
            },
            media_kind: MediaKind::Manga,
            files: Vec::new(),
            locked: FieldSet::EMPTY,
            has_cover: false,
            added_at: 0,
            updated_at: 0,
        }
    }

    fn form() -> BulkForm {
        BulkForm::new(&[book(3, "Berserk", Some(1990)), book(1, "Bersek", None)])
    }

    fn type_text(form: &mut BulkForm, text: &str) {
        for character in text.chars() {
            form.on_key(KeyEvent::from(KeyCode::Char(character)));
        }
    }

    fn control(form: &mut BulkForm, character: char) -> BulkAction {
        form.on_key(KeyEvent::new(
            KeyCode::Char(character),
            KeyModifiers::CONTROL,
        ))
    }

    fn focus(form: &mut BulkForm, field: usize) {
        while form.focus != field {
            form.on_key(KeyEvent::from(KeyCode::Tab));
        }
    }

    fn save(form: &mut BulkForm) -> (Vec<BookId>, BulkEdit) {
        match form.on_key(KeyEvent::from(KeyCode::Enter)) {
            BulkAction::Save { ids, edit } => (ids, *edit),
            other => panic!("expected a save, got {other:?}"),
        }
    }

    fn render(form: &BulkForm) -> String {
        let mut terminal = Terminal::new(TestBackend::new(80, 15)).unwrap();
        terminal
            .draw(|frame| form.render(frame, frame.area()))
            .unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }

    #[test]
    fn test_shared_values_are_prefilled_and_untouched_fields_kept() {
        let mut form = form();
        assert_eq!(form.ids.len(), 2);
        assert_eq!(form.inputs[index::AUTHORS].value(), "Kentaro Miura");
        assert_eq!(form.inputs[index::TAGS].value(), "manga; dark");
        assert_eq!(form.initial[index::SERIES], None, "the series differ");
        assert_eq!(form.initial[index::YEAR], None);
        let (ids, edit) = save(&mut form);
        assert_eq!(ids, [BookId(3), BookId(1)], "the given order");
        assert!(edit.is_empty());
    }

    #[test]
    fn test_typed_values_are_set_and_emptied_ones_cleared() {
        let mut form = form();
        focus(&mut form, index::SERIES);
        type_text(&mut form, "Berserk");
        focus(&mut form, index::NUMBER);
        type_text(&mut form, "1");
        focus(&mut form, index::LANGUAGE);
        control(&mut form, 'u');
        focus(&mut form, index::YEAR);
        type_text(&mut form, "1989");
        focus(&mut form, index::ADD_TAGS);
        type_text(&mut form, "seinen; classic");
        focus(&mut form, index::REMOVE_TAGS);
        type_text(&mut form, "dark");
        let (_, edit) = save(&mut form);
        assert_eq!(edit.series, Edit::Set("Berserk".into()));
        assert_eq!(edit.renumber_from, Some(1.0));
        assert_eq!(edit.language, Edit::Clear, "a shared value emptied");
        assert_eq!(edit.year, Edit::Set(1989));
        assert_eq!(edit.add_tags, ["seinen", "classic"]);
        assert_eq!(edit.remove_tags, ["dark"]);
        assert_eq!(edit.authors, Edit::Keep);
        assert_eq!(edit.tags, Edit::Keep);
    }

    #[test]
    fn test_control_d_clears_a_field_of_various_values() {
        let mut form = form();
        focus(&mut form, index::YEAR);
        assert!(render(&form).contains("various, kept"));
        control(&mut form, 'd');
        assert!(render(&form).contains("cleared on every book"));
        focus(&mut form, index::AUTHORS);
        control(&mut form, 'd');
        let (_, edit) = save(&mut form);
        assert_eq!((edit.year, edit.authors), (Edit::Clear, Edit::Clear));

        // Again: back to the shared value; typing undoes a clear too.
        control(&mut form, 'd');
        assert_eq!(form.inputs[index::AUTHORS].value(), "Kentaro Miura");
        focus(&mut form, index::YEAR);
        type_text(&mut form, "2001");
        focus(&mut form, index::NUMBER);
        type_text(&mut form, "4");
        control(&mut form, 'd');
        let (_, edit) = save(&mut form);
        assert_eq!(edit.authors, Edit::Keep);
        assert_eq!(edit.year, Edit::Set(2001));
        assert_eq!(edit.renumber_from, None, "the number is only emptied");
    }

    #[test]
    fn test_invalid_values_keep_the_form_open() {
        let mut form = form();
        focus(&mut form, index::NUMBER);
        type_text(&mut form, "x");
        assert_eq!(
            form.on_key(KeyEvent::from(KeyCode::Enter)),
            BulkAction::Continue
        );
        assert!(
            form.error.as_deref().unwrap().starts_with("Number from:"),
            "{:?}",
            form.error
        );
        assert!(render(&form).contains("is not a positive number"));
        control(&mut form, 'u');
        assert!(form.error.is_none(), "editing clears the error");
        focus(&mut form, index::YEAR);
        type_text(&mut form, "65");
        form.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(form.error.as_deref().unwrap().starts_with("Year:"));
        assert_eq!(
            form.on_key(KeyEvent::from(KeyCode::Esc)),
            BulkAction::Cancel
        );
    }

    #[test]
    fn test_focus_wraps_and_render_shows_the_fields() {
        let mut form = form();
        form.on_key(KeyEvent::from(KeyCode::Up));
        assert_eq!(form.focus, index::REMOVE_TAGS);
        form.on_key(KeyEvent::from(KeyCode::Down));
        assert_eq!(form.focus, index::AUTHORS);
        form.on_key(KeyEvent::from(KeyCode::BackTab));
        assert_eq!(form.focus, index::REMOVE_TAGS);
        let screen = render(&form);
        assert!(screen.contains("Edit 2 books"));
        assert!(screen.contains("Number from"));
        assert!(screen.contains("a number renumbers the books"));
        assert!(screen.contains("untouched: kept"));
        assert_eq!(form.height(), 13);
    }

    #[test]
    fn test_common_needs_every_book_to_agree() {
        let books = [book(1, "A", None), book(2, "A", None)];
        assert_eq!(
            common(&books, |book| book.metadata.series.clone().unwrap()),
            Some("A".to_owned())
        );
        assert_eq!(common(&[], |_| "x".to_owned()), Some(String::new()));
        assert!(!clearable(index::NUMBER) && clearable(index::TAGS));
    }
}
