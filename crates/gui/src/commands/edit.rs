//! The detail pane and the edit forms: a book with its synopsis as a
//! [`Document`] (never raw HTML) and its texts; edits checked and saved
//! through core's form logic ([`MetadataText`], [`BulkText`]), so the TUI
//! and the GUI validate alike; removal of many books.

use anyhow::Result;
use exlibrust_core::{
    Book, BookId, Document, FieldSet, RemoveFiles,
    library::form::{BulkText, FieldError, MetadataText, SharedText},
};
use serde::Serialize;
use tauri::State;

use crate::{
    commands::library::BulkEdited,
    error::{CommandError, ErrorKind, reject},
    state::{AppState, blocking},
};

/// What the detail pane and the edit form show.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BookDetail {
    /// The book.
    pub book: Book,
    /// Its synopsis, parsed (HTML or plain text) into blocks to render.
    pub synopsis: Option<Document>,
    /// Its metadata as the edit form shows it.
    pub text: MetadataText,
}

/// A book, its parsed synopsis and its form texts.
pub fn detail(state: &AppState, id: BookId) -> Result<BookDetail> {
    let book = state.library()?.book(id)?;
    let synopsis = book
        .metadata
        .synopsis
        .as_deref()
        .map(Document::from_synopsis)
        .filter(|document| !document.blocks.is_empty());
    let text = MetadataText::from_metadata(&book.metadata);
    Ok(BookDetail {
        book,
        synopsis,
        text,
    })
}

/// The problems of `text` as an edit of book `id` (empty: valid).
pub fn check(state: &AppState, id: BookId, text: &MetadataText) -> Result<Vec<FieldError>> {
    let book = state.library()?.book(id)?;
    Ok(text.to_metadata(&book.metadata).err().unwrap_or_default())
}

/// Saves `text` as the metadata of book `id`; the locked fields become
/// `locked` plus every field the edit changed.
pub fn save(state: &AppState, id: BookId, text: &MetadataText, locked: FieldSet) -> Result<Book> {
    let mut library = state.library()?;
    let original = library.book(id)?;
    let metadata = text.to_metadata(&original.metadata).map_err(invalid)?;
    let changed = FieldSet::changed(&original.metadata, &metadata);
    library.set_metadata(id, &metadata, FieldSet::EMPTY)?;
    library.set_locked(id, locked | changed)?;
    log::info!("book {id}: metadata edited");
    Ok(library.book(id)?)
}

/// The values the books share, for the bulk form.
pub fn shared(state: &AppState, ids: &[BookId]) -> Result<SharedText> {
    let library = state.library()?;
    let books = ids
        .iter()
        .map(|id| library.book(*id))
        .collect::<exlibrust_core::Result<Vec<_>>>()?;
    Ok(SharedText::of(&books))
}

/// Applies the bulk form to `ids`, in this order (the renumbering order).
pub fn save_many(state: &AppState, ids: &[BookId], text: &BulkText) -> Result<BulkEdited> {
    let edit = text.to_edit().map_err(invalid)?;
    let report = state.library()?.bulk_edit(ids, &edit)?;
    log::info!("bulk edit of {} books", report.changed.len());
    Ok(BulkEdited {
        changed: report.changed,
        renamed: report.renamed,
    })
}

/// Removes every one of `ids`; the count removed.
pub fn remove_many(state: &AppState, ids: &[BookId], files: RemoveFiles) -> Result<usize> {
    let mut library = state.library()?;
    for id in ids {
        library.remove(*id, files)?;
    }
    log::info!("{} books removed ({files:?})", ids.len());
    Ok(ids.len())
}

/// The field errors as one `invalid` error.
fn invalid(errors: Vec<FieldError>) -> anyhow::Error {
    let messages: Vec<String> = errors.into_iter().map(|error| error.message).collect();
    reject(ErrorKind::Invalid, messages.join("; "))
}

/// A book with its parsed synopsis and form texts.
#[tauri::command]
pub async fn book_detail(
    state: State<'_, AppState>,
    id: BookId,
) -> Result<BookDetail, CommandError> {
    let state = state.inner().clone();
    blocking(move || detail(&state, id)).await
}

/// Checks an edit of a book (empty: valid), for live validation.
#[tauri::command]
pub async fn check_edit(
    state: State<'_, AppState>,
    id: BookId,
    text: MetadataText,
) -> Result<Vec<FieldError>, CommandError> {
    let state = state.inner().clone();
    blocking(move || check(&state, id, &text)).await
}

/// Saves an edit of a book; answers the book as saved.
#[tauri::command]
pub async fn save_edit(
    state: State<'_, AppState>,
    id: BookId,
    text: MetadataText,
    locked: FieldSet,
) -> Result<Book, CommandError> {
    let state = state.inner().clone();
    blocking(move || save(&state, id, &text, locked)).await
}

/// The values the books share, to pre-fill the bulk form.
#[tauri::command]
pub async fn bulk_shared(
    state: State<'_, AppState>,
    ids: Vec<BookId>,
) -> Result<SharedText, CommandError> {
    let state = state.inner().clone();
    blocking(move || shared(&state, &ids)).await
}

/// Checks a bulk form (empty: valid).
#[tauri::command]
pub fn check_bulk(text: BulkText) -> Vec<FieldError> {
    text.to_edit().err().unwrap_or_default()
}

/// Applies a bulk form to the books, in this order.
#[tauri::command]
pub async fn save_bulk(
    state: State<'_, AppState>,
    ids: Vec<BookId>,
    text: BulkText,
) -> Result<BulkEdited, CommandError> {
    let state = state.inner().clone();
    blocking(move || save_many(&state, &ids, &text)).await
}

/// Removes books, keeping or deleting their files; answers the count.
#[tauri::command]
pub async fn remove_books(
    state: State<'_, AppState>,
    ids: Vec<BookId>,
    files: RemoveFiles,
) -> Result<usize, CommandError> {
    let state = state.inner().clone();
    blocking(move || remove_many(&state, &ids, files)).await
}

#[cfg(test)]
mod tests {
    use exlibrust_core::{
        BookMetadata, BookQuery,
        library::{Edit, form::FormField},
    };

    use super::*;
    use crate::test_support::Fixture;

    #[test]
    fn test_detail_parses_the_synopsis() {
        let fixture = Fixture::new("edit-detail");
        {
            let mut library = fixture.state.library().unwrap();
            let metadata = BookMetadata {
                title: Some("Dune".into()),
                synopsis: Some("<p>Spice <script>alert(1)</script>must <b>flow</b>.</p>".into()),
                ..BookMetadata::default()
            };
            library
                .set_metadata(fixture.epub, &metadata, FieldSet::EMPTY)
                .unwrap();
        }
        let detail = detail(&fixture.state, fixture.epub).unwrap();
        let synopsis = detail.synopsis.unwrap();
        assert_eq!(synopsis.to_text(), "Spice must flow.");
        assert_eq!(detail.text.title, "Dune");
        assert!(
            super::detail(&fixture.state, fixture.comic)
                .unwrap()
                .synopsis
                .is_none()
        );
    }

    #[test]
    fn test_save_checks_parses_and_locks_changed_fields() {
        let fixture = Fixture::new("edit-save");
        let mut text = detail(&fixture.state, fixture.epub).unwrap().text;
        text.year = "65".into();
        text.isbn = "123".into();
        let errors = check(&fixture.state, fixture.epub, &text).unwrap();
        assert_eq!(errors.len(), 2);
        assert_eq!(errors[0].field, FormField::Year);
        let error = save(&fixture.state, fixture.epub, &text, FieldSet::EMPTY).unwrap_err();
        assert_eq!(CommandError::from(error).kind, ErrorKind::Invalid);

        text.year = "1965".into();
        text.isbn = String::new();
        assert!(
            check(&fixture.state, fixture.epub, &text)
                .unwrap()
                .is_empty()
        );
        let saved = save(&fixture.state, fixture.epub, &text, FieldSet::LANGUAGE).unwrap();
        assert_eq!(saved.metadata.year, Some(1965));
        assert_eq!(saved.locked, FieldSet::YEAR | FieldSet::LANGUAGE);
        // Locks can be removed: they are replaced, not added to.
        let saved = save(
            &fixture.state,
            fixture.epub,
            &saved_text(&saved),
            FieldSet::EMPTY,
        )
        .unwrap();
        assert_eq!(saved.locked, FieldSet::EMPTY);
    }

    fn saved_text(book: &Book) -> MetadataText {
        MetadataText::from_metadata(&book.metadata)
    }

    #[test]
    fn test_bulk_shared_save_and_remove_many() {
        let fixture = Fixture::new("edit-bulk");
        let ids = [fixture.epub, fixture.comic];
        let shared = shared(&fixture.state, &ids).unwrap();
        assert_eq!(shared.series, None);
        assert!(
            check_bulk(BulkText {
                year: Edit::Set("12".into()),
                ..BulkText::default()
            })
            .len()
                == 1
        );
        let text = BulkText {
            series: Edit::Set("Classics".into()),
            renumber_from: "1".into(),
            ..BulkText::default()
        };
        let edited = save_many(&fixture.state, &ids, &text).unwrap();
        assert_eq!(edited.changed.len(), 2);
        let shared = super::shared(&fixture.state, &ids).unwrap();
        assert_eq!(shared.series.as_deref(), Some("Classics"));
        let invalid = BulkText {
            renumber_from: "x".into(),
            ..BulkText::default()
        };
        assert!(save_many(&fixture.state, &ids, &invalid).is_err());

        assert_eq!(
            remove_many(&fixture.state, &ids, RemoveFiles::Keep).unwrap(),
            2
        );
        let left = fixture
            .state
            .library()
            .unwrap()
            .books(&BookQuery::default())
            .unwrap();
        assert!(left.is_empty());
    }
}
