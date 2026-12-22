//! Metadata edit form: one text input per field, validation, rendering.

use exlibrust_core::{Book, BookId, BookMetadata, FieldSet, Isbn};
use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent},
    layout::{Position, Rect},
    style::Stylize,
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
};

use crate::{fields, input::Input, mouse::Hits, theme::Themed};

/// Input indices, in display order.
mod index {
    pub const TITLE: usize = 0;
    pub const AUTHORS: usize = 1;
    pub const SERIES: usize = 2;
    pub const NUMBER: usize = 3;
    pub const LANGUAGE: usize = 4;
    pub const PUBLISHER: usize = 5;
    pub const YEAR: usize = 6;
    pub const ISBN: usize = 7;
    pub const TAGS: usize = 8;
    pub const SYNOPSIS: usize = 9;
}

/// Field labels, in display order, and the lock bit each one maps to.
const FIELDS: [(&str, FieldSet); 10] = [
    ("Title", FieldSet::TITLE),
    ("Authors", FieldSet::AUTHORS),
    ("Series", FieldSet::SERIES),
    ("Number", FieldSet::SERIES),
    ("Language", FieldSet::LANGUAGE),
    ("Publisher", FieldSet::PUBLISHER),
    ("Year", FieldSet::YEAR),
    ("ISBN", FieldSet::ISBN),
    ("Tags", FieldSet::TAGS),
    ("Synopsis", FieldSet::SYNOPSIS),
];
pub(crate) const LABEL_WIDTH: u16 = 12;
/// Separator of list fields (authors, tags): names may contain commas.
pub(crate) const LIST_SEPARATOR: char = ';';

/// What the form asks the application to do after a key.
#[derive(Debug, PartialEq)]
pub enum FormAction {
    /// Keep editing.
    Continue,
    /// Close without saving.
    Cancel,
    /// Save `metadata` and lock the fields the user changed.
    Save {
        /// Edited book.
        id: BookId,
        /// New metadata.
        metadata: Box<BookMetadata>,
        /// Fields the user changed.
        lock: FieldSet,
    },
}

/// State of the edit form.
#[derive(Debug)]
pub struct EditForm {
    id: BookId,
    original: BookMetadata,
    locked: FieldSet,
    /// Text loaded in each input, to tell untouched fields apart.
    initial: Vec<String>,
    inputs: Vec<Input>,
    focus: usize,
    error: Option<String>,
}

impl EditForm {
    /// Form pre-filled with the book's metadata.
    pub fn new(book: &Book) -> Self {
        let metadata = &book.metadata;
        let text = |value: &Option<String>| value.clone().unwrap_or_default();
        let separator = format!("{LIST_SEPARATOR} ");
        let initial = vec![
            text(&metadata.title),
            metadata.authors.join(&separator),
            text(&metadata.series),
            metadata
                .series_index
                .map(|number| number.to_string())
                .unwrap_or_default(),
            text(&metadata.language),
            text(&metadata.publisher),
            metadata
                .year
                .map(|year| year.to_string())
                .unwrap_or_default(),
            metadata
                .isbn
                .as_ref()
                .map(|isbn| isbn.as_isbn13().to_owned())
                .unwrap_or_default(),
            metadata.tags.join(&separator),
            // One line: newlines are kept as long as the field is untouched.
            text(&metadata.synopsis).replace(['\r', '\n'], " "),
        ];
        Self {
            id: book.id,
            original: metadata.clone(),
            locked: book.locked,
            inputs: initial.iter().map(Input::new).collect(),
            initial,
            focus: 0,
            error: None,
        }
    }

    /// Handles a key: Tab/↓ and Shift-Tab/↑ move between fields, Enter
    /// saves, Esc cancels, anything else edits the focused field.
    pub fn on_key(&mut self, key: KeyEvent) -> FormAction {
        let count = self.inputs.len();
        match key.code {
            KeyCode::Esc => return FormAction::Cancel,
            KeyCode::Enter => match self.metadata() {
                Ok(metadata) => {
                    let lock = FieldSet::changed(&self.original, &metadata);
                    return FormAction::Save {
                        id: self.id,
                        metadata: Box::new(metadata),
                        lock,
                    };
                }
                Err(message) => self.error = Some(message),
            },
            KeyCode::Tab | KeyCode::Down => self.focus = (self.focus + 1) % count,
            KeyCode::BackTab | KeyCode::Up => self.focus = (self.focus + count - 1) % count,
            _ => {
                if self.inputs[self.focus].on_key(key) {
                    self.error = None;
                }
            }
        }
        FormAction::Continue
    }

    /// Metadata described by the inputs; untouched fields keep their
    /// original value exactly.
    ///
    /// # Errors
    ///
    /// A message for an invalid number, year or ISBN.
    pub fn metadata(&self) -> Result<BookMetadata, String> {
        let mut metadata = self.original.clone();
        let edited = |position: usize| -> Option<&str> {
            let value = self.inputs[position].value();
            (value != self.initial[position]).then_some(value.trim())
        };
        let text = |value: &str| (!value.is_empty()).then(|| value.to_owned());
        let list = |value: &str| -> Vec<String> {
            value
                .split(LIST_SEPARATOR)
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_owned)
                .collect()
        };
        if let Some(value) = edited(index::TITLE) {
            metadata.title = text(value);
        }
        if let Some(value) = edited(index::AUTHORS) {
            metadata.authors = list(value);
        }
        if let Some(value) = edited(index::SERIES) {
            metadata.series = text(value);
        }
        if let Some(value) = edited(index::NUMBER) {
            metadata.series_index = parse_number(value)?;
        }
        if let Some(value) = edited(index::LANGUAGE) {
            metadata.language = text(value);
        }
        if let Some(value) = edited(index::PUBLISHER) {
            metadata.publisher = text(value);
        }
        if let Some(value) = edited(index::YEAR) {
            metadata.year = parse_year(value)?;
        }
        if let Some(value) = edited(index::ISBN) {
            metadata.isbn = match text(value) {
                Some(isbn) => Some(Isbn::parse(&isbn).map_err(|error| format!("ISBN: {error}"))?),
                None => None,
            };
        }
        if let Some(value) = edited(index::TAGS) {
            metadata.tags = list(value);
        }
        if let Some(value) = edited(index::SYNOPSIS) {
            metadata.synopsis = text(value);
        }
        Ok(metadata)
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
        let block = Block::bordered().title(" Edit metadata ".bold().accent());
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let rows = fields::rows(area, self.inputs.len());
        let input_width = inner.width.saturating_sub(LABEL_WIDTH);
        for (index, ((label, field), input)) in FIELDS.iter().zip(&self.inputs).enumerate() {
            let focused = index == self.focus;
            let marker = if self.locked.contains(*field) {
                "*"
            } else {
                " "
            };
            let label = format!(
                "{marker}{label:<width$}",
                width = usize::from(LABEL_WIDTH - 1)
            );
            let label = if focused {
                label.bold().accent()
            } else {
                Span::from(label).muted()
            };
            let (text, column) = input.visible(input_width);
            frame.render_widget(
                Paragraph::new(Line::from(vec![label, text.into()])),
                rows[index],
            );
            if focused {
                let row = rows[index];
                frame.set_cursor_position(Position::new(row.x + LABEL_WIDTH + column, row.y));
            }
        }
        let footer = match &self.error {
            Some(message) => Line::from(message.as_str().error()),
            None => Line::from(
                format!("* locked field · lists separated by \"{LIST_SEPARATOR}\"").muted(),
            ),
        };
        frame.render_widget(Paragraph::new(footer), rows[self.inputs.len() + 1]);
    }

    /// Height of the popup needed to show every field.
    pub fn height(&self) -> u16 {
        u16::try_from(self.inputs.len()).unwrap_or(u16::MAX) + 4
    }
}

/// Parses a publication year (`1965`); empty means none.
pub(crate) fn parse_year(value: &str) -> Result<Option<i32>, String> {
    if value.is_empty() {
        return Ok(None);
    }
    match value.parse::<i32>() {
        Ok(year) if (1000..=9999).contains(&year) => Ok(Some(year)),
        _ => Err(format!("Year: \"{value}\" is not a year (1000 to 9999)")),
    }
}

/// Parses a series number (`3`, `1.5`, `1,5`); empty means none.
pub(crate) fn parse_number(value: &str) -> Result<Option<f32>, String> {
    if value.is_empty() {
        return Ok(None);
    }
    match value.replace(',', ".").parse::<f32>() {
        Ok(number) if number.is_finite() && number >= 0.0 => Ok(Some(number)),
        _ => Err(format!("Number: \"{value}\" is not a positive number")),
    }
}

#[cfg(test)]
mod tests {
    use exlibrust_core::MediaKind;
    use ratatui::{Terminal, backend::TestBackend, crossterm::event::KeyModifiers};

    use super::*;

    fn book() -> Book {
        Book {
            id: BookId(7),
            metadata: BookMetadata {
                title: Some("Dune".into()),
                authors: vec!["Frank Herbert".into()],
                synopsis: Some("Line one.\nLine two.".into()),
                isbn: Some(Isbn::parse("9780441013593").unwrap()),
                series: Some("Dune".into()),
                series_index: Some(1.0),
                tags: vec!["sf".into(), "classic".into()],
                ..BookMetadata::default()
            },
            media_kind: MediaKind::Book,
            files: Vec::new(),
            locked: FieldSet::TITLE,
            has_cover: false,
            added_at: 0,
            updated_at: 0,
        }
    }

    fn type_text(form: &mut EditForm, text: &str) {
        for character in text.chars() {
            form.on_key(KeyEvent::from(KeyCode::Char(character)));
        }
    }

    fn clear(form: &mut EditForm) {
        form.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    }

    fn focus(form: &mut EditForm, index: usize) {
        while form.focus != index {
            form.on_key(KeyEvent::from(KeyCode::Tab));
        }
    }

    #[test]
    fn test_untouched_form_saves_identical_metadata() {
        let mut form = EditForm::new(&book());
        let FormAction::Save { id, metadata, lock } = form.on_key(KeyEvent::from(KeyCode::Enter))
        else {
            panic!("expected a save");
        };
        assert_eq!(id, BookId(7));
        assert_eq!(*metadata, book().metadata, "synopsis newlines kept");
        assert_eq!(lock, FieldSet::EMPTY);
    }

    #[test]
    fn test_edited_fields_are_parsed_and_locked() {
        let mut form = EditForm::new(&book());
        focus(&mut form, index::AUTHORS);
        clear(&mut form);
        type_text(&mut form, "Herbert, Frank ;  Brian Herbert;");
        focus(&mut form, index::NUMBER);
        clear(&mut form);
        type_text(&mut form, "1,5");
        focus(&mut form, index::TAGS);
        clear(&mut form);
        focus(&mut form, index::ISBN);
        clear(&mut form);
        let FormAction::Save { metadata, lock, .. } = form.on_key(KeyEvent::from(KeyCode::Enter))
        else {
            panic!("expected a save");
        };
        assert_eq!(metadata.authors, ["Herbert, Frank", "Brian Herbert"]);
        assert_eq!(metadata.series_index, Some(1.5));
        assert!(metadata.tags.is_empty() && metadata.isbn.is_none());
        assert_eq!(
            lock,
            FieldSet::AUTHORS | FieldSet::SERIES | FieldSet::TAGS | FieldSet::ISBN
        );
    }

    #[test]
    fn test_invalid_values_keep_the_form_open() {
        let mut form = EditForm::new(&book());
        focus(&mut form, index::ISBN);
        type_text(&mut form, "0");
        assert_eq!(
            form.on_key(KeyEvent::from(KeyCode::Enter)),
            FormAction::Continue
        );
        assert!(form.error.as_deref().unwrap().starts_with("ISBN:"));
        type_text(&mut form, "x");
        assert!(form.error.is_none(), "typing clears the error");
        clear(&mut form);
        focus(&mut form, index::NUMBER);
        clear(&mut form);
        type_text(&mut form, "-2");
        form.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(form.error.as_deref().unwrap().starts_with("Number:"));
        assert_eq!(
            form.on_key(KeyEvent::from(KeyCode::Esc)),
            FormAction::Cancel
        );
    }

    #[test]
    fn test_focus_wraps_both_ways() {
        let mut form = EditForm::new(&book());
        form.on_key(KeyEvent::from(KeyCode::Up));
        assert_eq!(form.focus, index::SYNOPSIS);
        form.on_key(KeyEvent::from(KeyCode::Down));
        assert_eq!(form.focus, 0);
        form.on_key(KeyEvent::from(KeyCode::BackTab));
        assert_eq!(form.focus, index::SYNOPSIS);
    }

    #[test]
    fn test_year_is_edited_and_locked() {
        let mut form = EditForm::new(&book());
        focus(&mut form, index::YEAR);
        type_text(&mut form, "1965");
        let FormAction::Save { metadata, lock, .. } = form.on_key(KeyEvent::from(KeyCode::Enter))
        else {
            panic!("expected a save");
        };
        assert_eq!(metadata.year, Some(1965));
        assert_eq!(lock, FieldSet::YEAR);

        let mut dated = book();
        dated.metadata.year = Some(1965);
        let mut form = EditForm::new(&dated);
        focus(&mut form, index::YEAR);
        clear(&mut form);
        let FormAction::Save { metadata, .. } = form.on_key(KeyEvent::from(KeyCode::Enter)) else {
            panic!("expected a save");
        };
        assert_eq!(metadata.year, None, "cleared");
    }

    #[test]
    fn test_invalid_year_keeps_the_form_open() {
        let mut form = EditForm::new(&book());
        focus(&mut form, index::YEAR);
        type_text(&mut form, "65");
        assert_eq!(
            form.on_key(KeyEvent::from(KeyCode::Enter)),
            FormAction::Continue
        );
        assert!(form.error.as_deref().unwrap().starts_with("Year:"));
    }

    #[test]
    fn test_parse_year() {
        assert_eq!(parse_year(""), Ok(None));
        assert_eq!(parse_year("1965"), Ok(Some(1965)));
        for invalid in ["999", "10000", "-1965", "1965-08", "year"] {
            assert!(parse_year(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn test_parse_number() {
        assert_eq!(parse_number(""), Ok(None));
        assert_eq!(parse_number("3"), Ok(Some(3.0)));
        assert!(parse_number("NaN").is_err());
        assert!(parse_number("three").is_err());
    }

    #[test]
    fn test_render_shows_fields_locks_and_errors() {
        let mut form = EditForm::new(&book());
        let mut terminal = Terminal::new(TestBackend::new(60, 15)).unwrap();
        let draw = |terminal: &mut Terminal<TestBackend>, form: &EditForm| {
            terminal
                .draw(|frame| form.render(frame, frame.area()))
                .unwrap();
            let screen: String = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect();
            screen
        };
        let screen = draw(&mut terminal, &form);
        assert!(screen.contains("Edit metadata"));
        assert!(screen.contains("*Title"), "locked marker");
        assert!(screen.contains("Frank Herbert"));
        assert!(screen.contains("Line one. Line two."));
        assert!(screen.contains("locked field"));
        assert_eq!(form.height(), 14);
        focus(&mut form, index::NUMBER);
        type_text(&mut form, "x");
        form.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(draw(&mut terminal, &form).contains("is not a positive number"));
    }
}
