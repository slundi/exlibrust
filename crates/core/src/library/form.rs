//! Metadata as edit forms show it: one text per field, and its validation
//! (series number, year, ISBN, `;`-separated lists) back into metadata, for
//! one book ([`MetadataText`]) or for many at once ([`BulkText`] →
//! [`BulkEdit`]). Every front-end edits through these, so a value means the
//! same in the TUI and in the GUI.

use super::{Book, BulkEdit, Edit};
use crate::{BookMetadata, Isbn};

/// Separator of list fields (authors, tags): names may contain commas.
pub const LIST_SEPARATOR: char = ';';

/// A field of an edit form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum FormField {
    /// Title.
    Title,
    /// Authors, `;`-separated.
    Authors,
    /// Series name.
    Series,
    /// Position in the series (in a bulk edit: the first number of a
    /// renumbering).
    Number,
    /// BCP 47 language tag.
    Language,
    /// Publisher.
    Publisher,
    /// Publication year.
    Year,
    /// ISBN-10 or ISBN-13.
    Isbn,
    /// Tags, `;`-separated.
    Tags,
    /// Synopsis.
    Synopsis,
    /// Tags added to every book (bulk edit).
    AddTags,
    /// Tags removed from every book (bulk edit).
    RemoveTags,
}

/// An invalid field and why.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FieldError {
    /// The field.
    pub field: FormField,
    /// Message naming the field, e.g. `Year: "19" is not a year (1000 to 9999)`.
    pub message: String,
}

/// `items` joined with `"; "`.
///
/// # Examples
///
/// ```
/// use exlibrust_core::library::form::{join_list, split_list};
///
/// let authors = vec!["Gaiman, Neil".to_owned(), "Pratchett, Terry".to_owned()];
/// assert_eq!(join_list(&authors), "Gaiman, Neil; Pratchett, Terry");
/// assert_eq!(split_list(" Gaiman, Neil ;; Pratchett, Terry"), authors);
/// ```
#[must_use]
pub fn join_list(items: &[String]) -> String {
    items.join(&format!("{LIST_SEPARATOR} "))
}

/// The items of a `;`-separated list, trimmed, blank ones dropped.
#[must_use]
pub fn split_list(text: &str) -> Vec<String> {
    text.split(LIST_SEPARATOR)
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Parses a year (1000 to 9999); empty means none.
///
/// # Errors
///
/// A message naming the field for anything else.
///
/// # Examples
///
/// ```
/// use exlibrust_core::library::form::parse_year;
///
/// assert_eq!(parse_year("1965"), Ok(Some(1965)));
/// assert_eq!(parse_year(""), Ok(None));
/// assert!(parse_year("65").is_err());
/// ```
pub fn parse_year(value: &str) -> Result<Option<i32>, String> {
    if value.is_empty() {
        return Ok(None);
    }
    match value.parse::<i32>() {
        Ok(year) if (1000..=9999).contains(&year) => Ok(Some(year)),
        _ => Err(format!("Year: \"{value}\" is not a year (1000 to 9999)")),
    }
}

/// Parses a series number (`3`, `1.5`, `1,5`); empty means none.
///
/// # Errors
///
/// A message naming the field for a negative or non-numeric value.
///
/// # Examples
///
/// ```
/// use exlibrust_core::library::form::parse_number;
///
/// assert_eq!(parse_number("1,5"), Ok(Some(1.5)));
/// assert!(parse_number("-1").is_err());
/// ```
pub fn parse_number(value: &str) -> Result<Option<f32>, String> {
    if value.is_empty() {
        return Ok(None);
    }
    match value.replace(',', ".").parse::<f32>() {
        Ok(number) if number.is_finite() && number >= 0.0 => Ok(Some(number)),
        _ => Err(format!("Number: \"{value}\" is not a positive number")),
    }
}

/// The metadata of one book as an edit form shows it: one text per field.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MetadataText {
    /// Title.
    pub title: String,
    /// Authors, `;`-separated.
    pub authors: String,
    /// Series name.
    pub series: String,
    /// Position in the series.
    pub number: String,
    /// Language tag.
    pub language: String,
    /// Publisher.
    pub publisher: String,
    /// Year.
    pub year: String,
    /// ISBN (13 digits when known).
    pub isbn: String,
    /// Tags, `;`-separated.
    pub tags: String,
    /// Synopsis, as stored (HTML or text).
    pub synopsis: String,
}

impl MetadataText {
    /// The texts of `metadata`.
    #[must_use]
    pub fn from_metadata(metadata: &BookMetadata) -> Self {
        let text = |value: &Option<String>| value.clone().unwrap_or_default();
        Self {
            title: text(&metadata.title),
            authors: join_list(&metadata.authors),
            series: text(&metadata.series),
            number: metadata
                .series_index
                .map(|number| number.to_string())
                .unwrap_or_default(),
            language: text(&metadata.language),
            publisher: text(&metadata.publisher),
            year: metadata
                .year
                .map(|year| year.to_string())
                .unwrap_or_default(),
            isbn: metadata
                .isbn
                .as_ref()
                .map(|isbn| isbn.as_isbn13().to_owned())
                .unwrap_or_default(),
            tags: join_list(&metadata.tags),
            synopsis: text(&metadata.synopsis),
        }
    }

    /// The metadata these texts describe: a field whose text is unchanged
    /// from [`from_metadata`](Self::from_metadata)`(original)` keeps its
    /// original value exactly; an emptied one is cleared.
    ///
    /// # Errors
    ///
    /// Every invalid number, year or ISBN.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::{BookMetadata, library::form::{FormField, MetadataText}};
    ///
    /// let original = BookMetadata { title: Some("Dune".into()), ..Default::default() };
    /// let mut text = MetadataText::from_metadata(&original);
    /// text.year = "1965".into();
    /// assert_eq!(text.to_metadata(&original).unwrap().year, Some(1965));
    /// text.isbn = "123".into();
    /// assert_eq!(text.to_metadata(&original).unwrap_err()[0].field, FormField::Isbn);
    /// ```
    pub fn to_metadata(&self, original: &BookMetadata) -> Result<BookMetadata, Vec<FieldError>> {
        let initial = Self::from_metadata(original);
        let mut metadata = original.clone();
        let mut errors = Vec::new();
        let edited = |value: &String, before: &String| -> Option<String> {
            (value != before).then(|| value.trim().to_owned())
        };
        let text = |value: String| (!value.is_empty()).then_some(value);
        let mut check = |field: FormField, result: Result<(), String>| {
            if let Err(message) = result {
                errors.push(FieldError { field, message });
            }
        };
        if let Some(value) = edited(&self.title, &initial.title) {
            metadata.title = text(value);
        }
        if let Some(value) = edited(&self.authors, &initial.authors) {
            metadata.authors = split_list(&value);
        }
        if let Some(value) = edited(&self.series, &initial.series) {
            metadata.series = text(value);
        }
        if let Some(value) = edited(&self.number, &initial.number) {
            check(
                FormField::Number,
                parse_number(&value).map(|number| metadata.series_index = number),
            );
        }
        if let Some(value) = edited(&self.language, &initial.language) {
            metadata.language = text(value);
        }
        if let Some(value) = edited(&self.publisher, &initial.publisher) {
            metadata.publisher = text(value);
        }
        if let Some(value) = edited(&self.year, &initial.year) {
            check(
                FormField::Year,
                parse_year(&value).map(|year| metadata.year = year),
            );
        }
        if let Some(value) = edited(&self.isbn, &initial.isbn) {
            let isbn = match text(value) {
                Some(isbn) => Isbn::parse(&isbn)
                    .map(Some)
                    .map_err(|error| format!("ISBN: {error}")),
                None => Ok(None),
            };
            check(FormField::Isbn, isbn.map(|isbn| metadata.isbn = isbn));
        }
        if let Some(value) = edited(&self.tags, &initial.tags) {
            metadata.tags = split_list(&value);
        }
        if let Some(value) = edited(&self.synopsis, &initial.synopsis) {
            metadata.synopsis = text(value);
        }
        if errors.is_empty() {
            Ok(metadata)
        } else {
            Err(errors)
        }
    }
}

/// The values every one of `books` shares, as texts; `None` where they
/// differ. A bulk edit form starts with them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SharedText {
    /// Authors, `;`-separated.
    pub authors: Option<String>,
    /// Series name.
    pub series: Option<String>,
    /// Language tag.
    pub language: Option<String>,
    /// Publisher.
    pub publisher: Option<String>,
    /// Year.
    pub year: Option<String>,
    /// Tags, `;`-separated.
    pub tags: Option<String>,
}

impl SharedText {
    /// The values all of `books` share.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::{Book, BookId, BookMetadata, FieldSet, MediaKind};
    /// use exlibrust_core::library::form::SharedText;
    ///
    /// let book = |id, year| Book {
    ///     id: BookId(id),
    ///     metadata: BookMetadata { series: Some("Berserk".into()), year: Some(year), ..Default::default() },
    ///     media_kind: MediaKind::Manga,
    ///     files: Vec::new(),
    ///     locked: FieldSet::EMPTY,
    ///     has_cover: false,
    ///     added_at: 0,
    ///     updated_at: 0,
    /// };
    /// let shared = SharedText::of(&[book(1, 1990), book(2, 1992)]);
    /// assert_eq!(shared.series.as_deref(), Some("Berserk"));
    /// assert_eq!(shared.year, None);
    /// ```
    #[must_use]
    pub fn of(books: &[Book]) -> Self {
        let text = MetadataText::from_metadata;
        let common = |value: fn(MetadataText) -> String| {
            let mut values = books.iter().map(|book| value(text(&book.metadata)));
            let first = values.next().unwrap_or_default();
            values.all(|other| other == first).then_some(first)
        };
        Self {
            authors: common(|text| text.authors),
            series: common(|text| text.series),
            language: common(|text| text.language),
            publisher: common(|text| text.publisher),
            year: common(|text| text.year),
            tags: common(|text| text.tags),
        }
    }
}

/// A bulk edit form: each field kept, set to a text (blank: cleared) or
/// cleared on every book; the first number of a renumbering; tags added
/// and removed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BulkText {
    /// Authors, `;`-separated.
    pub authors: Edit<String>,
    /// Series name.
    pub series: Edit<String>,
    /// First number when renumbering the series (blank: no renumbering).
    pub renumber_from: String,
    /// Language tag.
    pub language: Edit<String>,
    /// Publisher.
    pub publisher: Edit<String>,
    /// Year.
    pub year: Edit<String>,
    /// Tags replacing every tag, `;`-separated.
    pub tags: Edit<String>,
    /// Tags added, `;`-separated.
    pub add_tags: String,
    /// Tags removed, `;`-separated.
    pub remove_tags: String,
}

impl BulkText {
    /// The [`BulkEdit`] of this form.
    ///
    /// # Errors
    ///
    /// Every invalid number or year.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::library::{Edit, form::BulkText};
    ///
    /// let form = BulkText {
    ///     series: Edit::Set(" Berserk ".into()),
    ///     renumber_from: "1".into(),
    ///     publisher: Edit::Set(" ".into()),
    ///     add_tags: "manga; dark".into(),
    ///     ..Default::default()
    /// };
    /// let edit = form.to_edit().unwrap();
    /// assert_eq!(edit.series, Edit::Set("Berserk".to_owned()));
    /// assert_eq!(edit.renumber_from, Some(1.0));
    /// assert_eq!(edit.publisher, Edit::Clear);
    /// assert_eq!(edit.add_tags, ["manga", "dark"]);
    /// ```
    pub fn to_edit(&self) -> Result<BulkEdit, Vec<FieldError>> {
        let mut errors = Vec::new();
        let year = match trimmed(&self.year) {
            Edit::Set(value) => match parse_year(value) {
                Ok(Some(year)) => Edit::Set(year),
                Ok(None) => Edit::Clear,
                Err(message) => {
                    errors.push(FieldError {
                        field: FormField::Year,
                        message,
                    });
                    Edit::Keep
                }
            },
            Edit::Clear => Edit::Clear,
            Edit::Keep => Edit::Keep,
        };
        let renumber_from = parse_number(self.renumber_from.trim()).unwrap_or_else(|message| {
            errors.push(FieldError {
                field: FormField::Number,
                message: message.replacen("Number", "Number from", 1),
            });
            None
        });
        let text = |edit: &Edit<String>| map(trimmed(edit), str::to_owned);
        let edit = BulkEdit {
            authors: map(trimmed(&self.authors), split_list),
            series: text(&self.series),
            renumber_from,
            language: text(&self.language),
            publisher: text(&self.publisher),
            year,
            tags: map(trimmed(&self.tags), split_list),
            remove_tags: split_list(&self.remove_tags),
            add_tags: split_list(&self.add_tags),
        };
        if errors.is_empty() {
            Ok(edit)
        } else {
            Err(errors)
        }
    }
}

/// A set text trimmed; a blank one clears.
fn trimmed(edit: &Edit<String>) -> Edit<&str> {
    match edit {
        Edit::Keep => Edit::Keep,
        Edit::Set(value) if value.trim().is_empty() => Edit::Clear,
        Edit::Set(value) => Edit::Set(value.trim()),
        Edit::Clear => Edit::Clear,
    }
}

/// Converts the value of a set field.
fn map<T, U>(edit: Edit<T>, convert: impl FnOnce(T) -> U) -> Edit<U> {
    match edit {
        Edit::Keep => Edit::Keep,
        Edit::Set(value) => Edit::Set(convert(value)),
        Edit::Clear => Edit::Clear,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BookId, FieldSet, MediaKind};

    fn dune() -> BookMetadata {
        BookMetadata {
            title: Some("Dune".into()),
            authors: vec!["Frank Herbert".into()],
            series: Some("Dune".into()),
            series_index: Some(1.0),
            isbn: Isbn::parse("9780441013593").ok(),
            synopsis: Some("<p>Spice.</p>\n<p>Sand.</p>".into()),
            tags: vec!["sf".into(), "classic".into()],
            ..BookMetadata::default()
        }
    }

    #[test]
    fn test_untouched_texts_keep_the_metadata_exactly() {
        let original = dune();
        let text = MetadataText::from_metadata(&original);
        assert_eq!(text.authors, "Frank Herbert");
        assert_eq!(text.tags, "sf; classic");
        assert_eq!(text.number, "1");
        assert_eq!(text.isbn, "9780441013593");
        assert_eq!(text.to_metadata(&original).unwrap(), original);
    }

    #[test]
    fn test_edited_texts_are_parsed_and_emptied_ones_cleared() {
        let original = dune();
        let mut text = MetadataText::from_metadata(&original);
        text.title = "  Dune Messiah ".into();
        text.number = "2,5".into();
        text.year = "1969".into();
        text.isbn = String::new();
        text.tags = "sf;;  sequel ".into();
        text.series = " ".into();
        let edited = text.to_metadata(&original).unwrap();
        assert_eq!(edited.title.as_deref(), Some("Dune Messiah"));
        assert_eq!(edited.series_index, Some(2.5));
        assert_eq!(edited.year, Some(1969));
        assert_eq!(edited.isbn, None);
        assert_eq!(edited.series, None);
        assert_eq!(edited.tags, ["sf", "sequel"]);
        assert_eq!(edited.synopsis, original.synopsis);
    }

    #[test]
    fn test_every_invalid_field_is_reported() {
        let original = dune();
        let mut text = MetadataText::from_metadata(&original);
        text.number = "two".into();
        text.year = "65".into();
        text.isbn = "978".into();
        let errors = text.to_metadata(&original).unwrap_err();
        let fields: Vec<FormField> = errors.iter().map(|error| error.field).collect();
        assert_eq!(
            fields,
            [FormField::Number, FormField::Year, FormField::Isbn]
        );
        assert_eq!(
            errors[1].message,
            "Year: \"65\" is not a year (1000 to 9999)"
        );
        assert!(errors[2].message.starts_with("ISBN: "));
    }

    #[test]
    fn test_parsers_accept_blank_and_reject_out_of_range() {
        assert_eq!(parse_year(""), Ok(None));
        assert!(parse_year("10000").is_err());
        assert_eq!(parse_number("3"), Ok(Some(3.0)));
        assert_eq!(
            parse_number("x"),
            Err("Number: \"x\" is not a positive number".to_owned())
        );
        assert!(parse_number("inf").is_err());
        assert!(split_list(" ; ").is_empty());
    }

    #[test]
    fn test_shared_values_of_books() {
        let book = |id, metadata| Book {
            id: BookId(id),
            metadata,
            media_kind: MediaKind::Book,
            files: Vec::new(),
            locked: FieldSet::EMPTY,
            has_cover: false,
            added_at: 0,
            updated_at: 0,
        };
        let mut other = dune();
        other.tags = vec!["sf".into()];
        let shared = SharedText::of(&[book(1, dune()), book(2, other)]);
        assert_eq!(shared.authors.as_deref(), Some("Frank Herbert"));
        assert_eq!(shared.tags, None);
        assert_eq!(shared.year.as_deref(), Some(""));
        assert_eq!(SharedText::of(&[]).series.as_deref(), Some(""));
    }

    #[test]
    fn test_bulk_text_to_edit() {
        let form = BulkText {
            authors: Edit::Set("A; B".into()),
            year: Edit::Set(String::new()),
            tags: Edit::Clear,
            remove_tags: "old".into(),
            ..BulkText::default()
        };
        let edit = form.to_edit().unwrap();
        assert_eq!(edit.authors, Edit::Set(vec!["A".into(), "B".into()]));
        assert_eq!(edit.year, Edit::Clear);
        assert_eq!(edit.tags, Edit::Clear);
        assert_eq!(edit.remove_tags, ["old"]);
        assert_eq!(edit.language, Edit::Keep);

        let invalid = BulkText {
            renumber_from: "-2".into(),
            year: Edit::Set("2k".into()),
            ..BulkText::default()
        };
        let errors = invalid.to_edit().unwrap_err();
        assert_eq!(errors[0].field, FormField::Year);
        assert_eq!(errors[1].field, FormField::Number);
        assert!(errors[1].message.starts_with("Number from: "));
    }
}
