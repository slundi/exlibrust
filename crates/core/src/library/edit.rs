//! Metadata edits: user edits (which lock fields), automatic merges (which
//! respect locks) and lock management.

use rusqlite::params;

use super::{
    BookId, FieldSet, Library,
    files::{commit_or_undo, relocate},
    store::{locked_fields, write_metadata},
};
use crate::{BookMetadata, Error, Result};

/// What [`Library::apply_match`] did.
#[derive(Debug)]
pub struct AppliedMatch {
    /// Fields whose value changed.
    pub changed: FieldSet,
    /// The cover given: whether it became the thumbnail (`None` when none
    /// was given).
    pub cover: Option<Result<()>>,
}

impl AppliedMatch {
    /// A cover was given and it is now the book's thumbnail.
    #[must_use]
    pub fn cover_added(&self) -> bool {
        matches!(self.cover, Some(Ok(())))
    }

    /// Nothing changed: no field, no cover.
    #[must_use]
    pub fn is_unchanged(&self) -> bool {
        self.changed.is_empty() && !self.cover_added()
    }
}

impl Library {
    /// Replaces the metadata of a book (user edit) and adds `lock` to its
    /// locked fields. In managed mode the files are renamed to match.
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], database or I/O errors (nothing is changed).
    pub fn set_metadata(
        &mut self,
        id: BookId,
        metadata: &BookMetadata,
        lock: FieldSet,
    ) -> Result<()> {
        let transaction = self.connection.transaction()?;
        let locked = locked_fields(&transaction, id)?;
        write_metadata(&transaction, id, metadata, true)?;
        transaction.execute(
            "UPDATE books SET locked = ?1 WHERE id = ?2",
            params![(locked | lock).bits(), id.0],
        )?;
        let moves = relocate(&transaction, &self.root, self.mode, &self.pattern, id)?;
        commit_or_undo(transaction, &[self.root.as_path()], &moves)
    }

    /// Applies metadata from an automatic source (embedded file, online
    /// match): every non-empty incoming field replaces the current value,
    /// except locked fields. Returns the fields that changed.
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], database or I/O errors.
    pub fn merge_metadata(&mut self, id: BookId, incoming: &BookMetadata) -> Result<FieldSet> {
        let book = self.book(id)?;
        let (merged, changed) = merge_incoming(&book.metadata, incoming, book.locked);
        if !changed.is_empty() {
            let transaction = self.connection.transaction()?;
            write_metadata(&transaction, id, &merged, true)?;
            let moves = relocate(&transaction, &self.root, self.mode, &self.pattern, id)?;
            commit_or_undo(transaction, &[self.root.as_path()], &moves)?;
        }
        Ok(changed)
    }

    /// Applies an online match: its metadata with
    /// [`Library::merge_metadata`] (locked fields kept), then `cover` (the
    /// downloaded image of the match, if any) as the book's thumbnail with
    /// [`Library::set_cover`], `height` pixels high at most. A cover that
    /// cannot be used does not undo the metadata: it is reported in
    /// [`AppliedMatch::cover`].
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use exlibrust_core::{BookId, BookMetadata, Library};
    ///
    /// let mut library = Library::open("/srv/books".as_ref())?;
    /// let incoming = BookMetadata { publisher: Some("Ace".into()), ..Default::default() };
    /// let applied = library.apply_match(BookId(1), &incoming, None, 300)?;
    /// println!("{} fields changed", applied.changed.bits().count_ones());
    /// # Ok::<(), exlibrust_core::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], database or I/O errors of the metadata
    /// (nothing is changed then).
    pub fn apply_match(
        &mut self,
        id: BookId,
        incoming: &BookMetadata,
        cover: Option<&[u8]>,
        height: u32,
    ) -> Result<AppliedMatch> {
        let changed = self.merge_metadata(id, incoming)?;
        let cover = cover.map(|image| {
            self.set_cover(id, image, height)
                .inspect_err(|error| log::warn!("book {id}: cover not applied: {error}"))
        });
        Ok(AppliedMatch { changed, cover })
    }

    /// Replaces the set of locked fields.
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], database errors.
    pub fn set_locked(&mut self, id: BookId, locked: FieldSet) -> Result<()> {
        let updated = self.connection.execute(
            "UPDATE books SET locked = ?1 WHERE id = ?2",
            params![locked.bits(), id.0],
        )?;
        if updated == 0 {
            return Err(Error::BookNotFound(id.0));
        }
        Ok(())
    }
}

/// What [`Library::merge_metadata`] makes of `current` with `incoming`, and
/// the fields that change: every non-empty incoming field replaces the
/// current value, except the `locked` ones. Shows a merge before it is
/// applied.
///
/// # Examples
///
/// ```
/// use exlibrust_core::{BookMetadata, FieldSet, library::merge_incoming};
///
/// let current = BookMetadata { title: Some("Dune".into()), ..Default::default() };
/// let incoming = BookMetadata {
///     title: Some("DUNE".into()),
///     year: Some(1965),
///     ..Default::default()
/// };
/// let (merged, changed) = merge_incoming(&current, &incoming, FieldSet::TITLE);
/// assert_eq!(merged.title.as_deref(), Some("Dune"));
/// assert_eq!(merged.year, Some(1965));
/// assert_eq!(changed, FieldSet::YEAR);
/// ```
#[must_use]
pub fn merge_incoming(
    current: &BookMetadata,
    incoming: &BookMetadata,
    locked: FieldSet,
) -> (BookMetadata, FieldSet) {
    let mut merged = current.clone();
    let mut merge = Merge {
        locked,
        changed: FieldSet::EMPTY,
    };
    merge.option(FieldSet::TITLE, &incoming.title, &mut merged.title);
    merge.list(FieldSet::AUTHORS, &incoming.authors, &mut merged.authors);
    merge.option(FieldSet::SYNOPSIS, &incoming.synopsis, &mut merged.synopsis);
    merge.option(FieldSet::ISBN, &incoming.isbn, &mut merged.isbn);
    merge.option(FieldSet::LANGUAGE, &incoming.language, &mut merged.language);
    merge.option(
        FieldSet::PUBLISHER,
        &incoming.publisher,
        &mut merged.publisher,
    );
    let series = differs(&incoming.series, &merged.series)
        || (incoming.series.is_some() && differs(&incoming.series_index, &merged.series_index));
    if merge.allows(FieldSet::SERIES, series) {
        merged.series.clone_from(&incoming.series);
        merged.series_index = incoming.series_index;
    }
    merge.list(FieldSet::TAGS, &incoming.tags, &mut merged.tags);
    merge.option(FieldSet::YEAR, &incoming.year, &mut merged.year);
    (merged, merge.changed)
}

/// Field-by-field merge state: which fields are locked, which changed.
struct Merge {
    locked: FieldSet,
    changed: FieldSet,
}

impl Merge {
    /// Whether `field` may take a different incoming value; records it as changed.
    fn allows(&mut self, field: FieldSet, different: bool) -> bool {
        let allowed = different && !self.locked.contains(field);
        if allowed {
            self.changed |= field;
        }
        allowed
    }

    fn option<T: Clone + PartialEq>(
        &mut self,
        field: FieldSet,
        incoming: &Option<T>,
        current: &mut Option<T>,
    ) {
        if self.allows(field, differs(incoming, current)) {
            current.clone_from(incoming);
        }
    }

    fn list(&mut self, field: FieldSet, incoming: &[String], current: &mut Vec<String>) {
        let different = !incoming.is_empty() && incoming != current.as_slice();
        if self.allows(field, different) {
            *current = incoming.to_vec();
        }
    }
}

/// An empty incoming value never replaces the current one.
fn differs<T: PartialEq>(incoming: &Option<T>, current: &Option<T>) -> bool {
    incoming.is_some() && incoming != current
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_differs_ignores_empty_incoming() {
        assert!(differs(&Some(1), &None));
        assert!(differs(&Some(1), &Some(2)));
        assert!(!differs(&Some(1), &Some(1)));
        assert!(!differs::<i32>(&None, &Some(1)));
    }

    #[test]
    fn test_merge_skips_locked_fields() {
        let mut merge = Merge {
            locked: FieldSet::TITLE,
            changed: FieldSet::EMPTY,
        };
        let mut title = Some("Kept".to_owned());
        merge.option(FieldSet::TITLE, &Some("New".to_owned()), &mut title);
        let mut tags = vec!["old".to_owned()];
        merge.list(FieldSet::TAGS, &["new".to_owned()], &mut tags);
        merge.list(FieldSet::AUTHORS, &[], &mut Vec::new());
        assert_eq!(title.as_deref(), Some("Kept"));
        assert_eq!(tags, ["new"]);
        assert_eq!(merge.changed, FieldSet::TAGS);
    }
}
