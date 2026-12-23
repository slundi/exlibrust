//! Bulk edits: the same partial change applied to many books in one
//! transaction, locking the edited fields.

use rusqlite::params;

use super::{
    BookId, FieldSet, FileRename, Library, LibraryMode,
    files::commit_or_undo,
    rename,
    store::{delete_orphans, locked_fields, read_book, write_metadata},
};
use crate::{BookMetadata, Result};

/// What a [`BulkEdit`] does to one field.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum Edit<T> {
    /// Leave the field as it is (the default).
    #[default]
    Keep,
    /// Replace the value. A blank text (or an empty author list) clears it.
    Set(T),
    /// Empty the field.
    Clear,
}

impl<T> Edit<T> {
    /// `true` unless [`Edit::Keep`].
    #[must_use]
    pub const fn is_edit(&self) -> bool {
        !matches!(self, Self::Keep)
    }
}

/// A partial edit applied to many books by [`Library::bulk_edit`]. Fields
/// left at their default are not touched.
///
/// # Examples
///
/// ```
/// use exlibrust_core::{FieldSet, library::{BulkEdit, Edit}};
///
/// let edit = BulkEdit {
///     series: Edit::Set("Berserk".into()),
///     renumber_from: Some(1.0),
///     add_tags: vec!["manga".into()],
///     ..Default::default()
/// };
/// assert_eq!(edit.fields(), FieldSet::SERIES | FieldSet::TAGS);
/// ```
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BulkEdit {
    /// Authors, in order.
    pub authors: Edit<Vec<String>>,
    /// Series name. Clearing it also clears the position in the series;
    /// setting it keeps each book's position (see `renumber_from`).
    pub series: Edit<String>,
    /// Numbers the books in the series from this value, step 1, in the order
    /// they are given to [`Library::bulk_edit`].
    pub renumber_from: Option<f32>,
    /// BCP 47 language tag.
    pub language: Edit<String>,
    /// Publisher.
    pub publisher: Edit<String>,
    /// Publication year.
    pub year: Edit<i32>,
    /// Replaces every tag (applied before `remove_tags` and `add_tags`).
    pub tags: Edit<Vec<String>>,
    /// Tags removed, case ignored.
    pub remove_tags: Vec<String>,
    /// Tags appended when missing, case ignored.
    pub add_tags: Vec<String>,
}

impl BulkEdit {
    /// The fields this edit changes, which [`Library::bulk_edit`] locks.
    #[must_use]
    pub fn fields(&self) -> FieldSet {
        let mut fields = FieldSet::EMPTY;
        let mut mark = |edited: bool, field: FieldSet| {
            if edited {
                fields |= field;
            }
        };
        mark(self.authors.is_edit(), FieldSet::AUTHORS);
        mark(
            self.series.is_edit() || self.renumber_from.is_some(),
            FieldSet::SERIES,
        );
        mark(self.language.is_edit(), FieldSet::LANGUAGE);
        mark(self.publisher.is_edit(), FieldSet::PUBLISHER);
        mark(self.year.is_edit(), FieldSet::YEAR);
        mark(
            self.tags.is_edit() || !self.remove_tags.is_empty() || !self.add_tags.is_empty(),
            FieldSet::TAGS,
        );
        fields
    }

    /// `true` when the edit changes nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fields().is_empty()
    }

    /// Applies the edit to the metadata of the book at `position` in the
    /// edited list.
    fn apply(&self, metadata: &mut BookMetadata, position: usize) {
        match &self.authors {
            Edit::Keep => {}
            Edit::Set(authors) => metadata.authors = clean_list(authors),
            Edit::Clear => metadata.authors.clear(),
        }
        if self.series == Edit::Clear {
            metadata.series = None;
            metadata.series_index = None;
        } else {
            set_text(&mut metadata.series, &self.series);
            if metadata.series.is_none() {
                metadata.series_index = None;
            } else if let Some(start) = self.renumber_from {
                let offset = f32::from(u16::try_from(position).unwrap_or(u16::MAX));
                metadata.series_index = Some(start + offset);
            }
        }
        set_text(&mut metadata.language, &self.language);
        set_text(&mut metadata.publisher, &self.publisher);
        match self.year {
            Edit::Keep => {}
            Edit::Set(year) => metadata.year = Some(year),
            Edit::Clear => metadata.year = None,
        }
        match &self.tags {
            Edit::Keep => {}
            Edit::Set(tags) => metadata.tags = clean_list(tags),
            Edit::Clear => metadata.tags.clear(),
        }
        let removed: Vec<String> = self
            .remove_tags
            .iter()
            .map(|tag| tag.trim().to_lowercase())
            .collect();
        metadata
            .tags
            .retain(|tag| !removed.contains(&tag.to_lowercase()));
        for tag in clean_list(&self.add_tags) {
            let lowered = tag.to_lowercase();
            if !metadata
                .tags
                .iter()
                .any(|existing| existing.to_lowercase() == lowered)
            {
                metadata.tags.push(tag);
            }
        }
    }
}

/// Outcome of [`Library::bulk_edit`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BulkEditReport {
    /// Books whose metadata changed (the others only had fields locked).
    pub changed: Vec<BookId>,
    /// Library copies renamed after the [pattern](Library::pattern).
    pub renamed: Vec<FileRename>,
}

impl Library {
    /// Applies `edit` to every book of `books` in one transaction and locks
    /// the edited fields ([`BulkEdit::fields`]) on all of them, as a user
    /// edit does. In managed mode the copies are renamed after the pattern.
    /// `books` keeps its order (used by [`BulkEdit::renumber_from`]);
    /// repeated ids count once.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use exlibrust_core::{BookId, Library, library::{BulkEdit, Edit}};
    ///
    /// let mut library = Library::open("/srv/books".as_ref())?;
    /// let edit = BulkEdit { language: Edit::Set("fr".into()), ..Default::default() };
    /// let report = library.bulk_edit(&[BookId(1), BookId(2)], &edit)?;
    /// println!("{} books changed", report.changed.len());
    /// # Ok::<(), exlibrust_core::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`](crate::Error::BookNotFound), database or I/O
    /// errors; nothing is changed then (renamed files are moved back).
    pub fn bulk_edit(&mut self, books: &[BookId], edit: &BulkEdit) -> Result<BulkEditReport> {
        let lock = edit.fields();
        let mut ids: Vec<BookId> = Vec::with_capacity(books.len());
        for id in books {
            if !ids.contains(id) {
                ids.push(*id);
            }
        }
        let mut report = BulkEditReport::default();
        if lock.is_empty() || ids.is_empty() {
            return Ok(report);
        }

        let transaction = self.connection.transaction()?;
        for (position, id) in ids.iter().enumerate() {
            let current = read_book(&transaction, &self.root, *id)?.metadata;
            let mut edited = current.clone();
            edit.apply(&mut edited, position);
            if !FieldSet::changed(&current, &edited).is_empty() {
                write_metadata(&transaction, *id, &edited, false)?;
                report.changed.push(*id);
            }
            let locked = locked_fields(&transaction, *id)?;
            transaction.execute(
                "UPDATE books SET locked = ?1 WHERE id = ?2",
                params![(locked | lock).bits(), id.0],
            )?;
        }
        delete_orphans(&transaction)?;

        let moves = if self.mode == LibraryMode::Managed && !report.changed.is_empty() {
            let planned = rename::plan(
                &transaction,
                &self.root,
                &self.pattern,
                &report.changed,
                None,
            )?;
            report.renamed = planned.iter().map(|item| item.rename.clone()).collect();
            rename::apply(&transaction, &[self.root.as_path()], &planned)?
        } else {
            Vec::new()
        };
        commit_or_undo(transaction, &[self.root.as_path()], &moves)?;
        log::info!(
            "bulk edit of {} books: {} changed, {} files renamed",
            ids.len(),
            report.changed.len(),
            report.renamed.len()
        );
        Ok(report)
    }
}

/// Applies a text edit; a blank value clears the field.
fn set_text(field: &mut Option<String>, edit: &Edit<String>) {
    match edit {
        Edit::Keep => {}
        Edit::Set(value) => {
            let value = value.trim();
            *field = (!value.is_empty()).then(|| value.to_owned());
        }
        Edit::Clear => *field = None,
    }
}

/// Trimmed values without blanks, first occurrence kept (case ignored).
fn clean_list(values: &[String]) -> Vec<String> {
    let mut cleaned: Vec<String> = Vec::with_capacity(values.len());
    for value in values.iter().map(|value| value.trim()) {
        let lowered = value.to_lowercase();
        if !value.is_empty() && !cleaned.iter().any(|kept| kept.to_lowercase() == lowered) {
            cleaned.push(value.to_owned());
        }
    }
    cleaned
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> BookMetadata {
        BookMetadata {
            title: Some("Berserk".into()),
            authors: vec!["Kentaro Miura".into()],
            series: Some("Old".into()),
            series_index: Some(7.0),
            language: Some("en".into()),
            publisher: Some("Dark Horse".into()),
            year: Some(1990),
            tags: vec!["Manga".into(), "Dark".into()],
            ..Default::default()
        }
    }

    fn edited(edit: &BulkEdit, position: usize) -> BookMetadata {
        let mut metadata = book();
        edit.apply(&mut metadata, position);
        metadata
    }

    #[test]
    fn test_default_edit_is_empty_and_changes_nothing() {
        let edit = BulkEdit::default();
        assert!(edit.is_empty());
        assert_eq!(edited(&edit, 3), book());
        assert!(!Edit::<i32>::Keep.is_edit());
        assert!(Edit::<i32>::Clear.is_edit());
    }

    #[test]
    fn test_fields_lists_every_edited_field() {
        let edit = BulkEdit {
            authors: Edit::Clear,
            series: Edit::Set("S".into()),
            language: Edit::Set("fr".into()),
            publisher: Edit::Clear,
            year: Edit::Set(2000),
            remove_tags: vec!["x".into()],
            ..Default::default()
        };
        assert_eq!(
            edit.fields(),
            FieldSet::AUTHORS
                | FieldSet::SERIES
                | FieldSet::LANGUAGE
                | FieldSet::PUBLISHER
                | FieldSet::YEAR
                | FieldSet::TAGS
        );
        let renumber = BulkEdit {
            renumber_from: Some(1.0),
            ..Default::default()
        };
        assert_eq!(renumber.fields(), FieldSet::SERIES);
    }

    #[test]
    fn test_set_and_clear_text_fields() {
        let edit = BulkEdit {
            authors: Edit::Set(vec![" A ".into(), "a".into(), "".into(), "B".into()]),
            language: Edit::Set(" fr ".into()),
            publisher: Edit::Set("  ".into()),
            year: Edit::Clear,
            ..Default::default()
        };
        let metadata = edited(&edit, 0);
        assert_eq!(metadata.authors, ["A", "B"]);
        assert_eq!(metadata.language.as_deref(), Some("fr"));
        assert_eq!(metadata.publisher, None, "blank clears");
        assert_eq!(metadata.year, None);
        assert_eq!(metadata.title.as_deref(), Some("Berserk"), "untouched");
        let set_year = BulkEdit {
            year: Edit::Set(1989),
            authors: Edit::Clear,
            language: Edit::Clear,
            ..Default::default()
        };
        let metadata = edited(&set_year, 0);
        assert_eq!(metadata.year, Some(1989));
        assert!(metadata.authors.is_empty() && metadata.language.is_none());
    }

    #[test]
    fn test_series_keeps_clears_or_renumbers_positions() {
        let rename = BulkEdit {
            series: Edit::Set("Berserk".into()),
            ..Default::default()
        };
        let metadata = edited(&rename, 4);
        assert_eq!(
            (metadata.series.as_deref(), metadata.series_index),
            (Some("Berserk"), Some(7.0))
        );
        let renumber = BulkEdit {
            renumber_from: Some(1.0),
            ..Default::default()
        };
        assert_eq!(edited(&renumber, 2).series_index, Some(3.0));
        let clear = BulkEdit {
            series: Edit::Clear,
            renumber_from: Some(1.0),
            ..Default::default()
        };
        let metadata = edited(&clear, 0);
        assert_eq!((metadata.series, metadata.series_index), (None, None));
        let blank = BulkEdit {
            series: Edit::Set(" ".into()),
            renumber_from: Some(1.0),
            ..Default::default()
        };
        assert_eq!(edited(&blank, 0).series_index, None, "no series, no number");
    }

    #[test]
    fn test_tags_are_replaced_then_removed_then_added() {
        let edit = BulkEdit {
            remove_tags: vec![" manga ".into()],
            add_tags: vec!["dark".into(), "Seinen".into(), "seinen".into()],
            ..Default::default()
        };
        assert_eq!(edited(&edit, 0).tags, ["Dark", "Seinen"]);
        let replace = BulkEdit {
            tags: Edit::Set(vec!["A".into(), "B".into()]),
            remove_tags: vec!["b".into()],
            add_tags: vec!["C".into()],
            ..Default::default()
        };
        assert_eq!(edited(&replace, 0).tags, ["A", "C"]);
        let clear = BulkEdit {
            tags: Edit::Clear,
            ..Default::default()
        };
        assert!(edited(&clear, 0).tags.is_empty());
    }
}
