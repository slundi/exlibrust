//! Reading state: last position per book (restored when a reader opens it)
//! and user bookmarks.

use rusqlite::{Connection, OptionalExtension, params};

use super::{BookId, Library, now, store::to_f32};
use crate::{Error, Result};

/// A place in a book, as understood by the readers.
///
/// For EPUB books `chapter` is the reading-order index and `offset` the block
/// index inside the chapter document; for comics `chapter` is 0 and `offset`
/// the page index.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Position {
    /// Chapter index (reading order).
    pub chapter: u32,
    /// Block (EPUB) or page (comic) index.
    pub offset: u32,
}

/// Last reading position of a book.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Progress {
    /// Where the reader was.
    pub position: Position,
    /// Estimated fraction of the book read, from 0 to 1.
    pub fraction: f32,
    /// When it was saved (seconds since the Unix epoch).
    pub updated_at: i64,
}

/// Identifier of a [`Bookmark`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(transparent)
)]
pub struct BookmarkId(pub i64);

/// A user bookmark.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Bookmark {
    /// Bookmark identifier.
    pub id: BookmarkId,
    /// Bookmarked place.
    pub position: Position,
    /// User label (the readers default to a text snippet or page number).
    pub label: String,
    /// When it was created (seconds since the Unix epoch).
    pub created_at: i64,
}

impl Library {
    /// Last saved reading position of a book, if any.
    ///
    /// # Errors
    ///
    /// Database errors.
    pub fn progress(&self, id: BookId) -> Result<Option<Progress>> {
        Ok(self
            .connection
            .query_row(
                "SELECT chapter, chapter_offset, percent, updated_at
                 FROM reading_progress WHERE book_id = ?1",
                [id.0],
                |row| {
                    Ok(Progress {
                        position: Position {
                            chapter: row.get(0)?,
                            offset: row.get(1)?,
                        },
                        fraction: to_f32(row.get(2)?),
                        updated_at: row.get(3)?,
                    })
                },
            )
            .optional()?)
    }

    /// Saves the reading position of a book (`fraction` is clamped to 0..=1).
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], database errors.
    pub fn set_progress(&self, id: BookId, position: Position, fraction: f32) -> Result<()> {
        ensure_book(&self.connection, id)?;
        let fraction = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.connection.execute(
            "INSERT INTO reading_progress (book_id, chapter, chapter_offset, percent, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (book_id) DO UPDATE SET
                chapter = excluded.chapter,
                chapter_offset = excluded.chapter_offset,
                percent = excluded.percent,
                updated_at = excluded.updated_at",
            params![
                id.0,
                position.chapter,
                position.offset,
                f64::from(fraction),
                now()
            ],
        )?;
        Ok(())
    }

    /// Bookmarks of a book, in reading order.
    ///
    /// # Errors
    ///
    /// Database errors.
    pub fn bookmarks(&self, id: BookId) -> Result<Vec<Bookmark>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT id, chapter, chapter_offset, label, created_at FROM bookmarks
             WHERE book_id = ?1 ORDER BY chapter, chapter_offset, id",
        )?;
        let bookmarks = statement
            .query_map([id.0], |row| {
                Ok(Bookmark {
                    id: BookmarkId(row.get(0)?),
                    position: Position {
                        chapter: row.get(1)?,
                        offset: row.get(2)?,
                    },
                    label: row.get(3)?,
                    created_at: row.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(bookmarks)
    }

    /// Adds a bookmark to a book.
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], database errors.
    pub fn add_bookmark(&self, id: BookId, position: Position, label: &str) -> Result<BookmarkId> {
        ensure_book(&self.connection, id)?;
        self.connection.execute(
            "INSERT INTO bookmarks (book_id, chapter, chapter_offset, label, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id.0, position.chapter, position.offset, label, now()],
        )?;
        Ok(BookmarkId(self.connection.last_insert_rowid()))
    }

    /// Removes a bookmark. Returns whether it existed.
    ///
    /// # Errors
    ///
    /// Database errors.
    pub fn remove_bookmark(&self, id: BookmarkId) -> Result<bool> {
        Ok(self
            .connection
            .execute("DELETE FROM bookmarks WHERE id = ?1", [id.0])?
            > 0)
    }
}

fn ensure_book(connection: &Connection, id: BookId) -> Result<()> {
    connection
        .query_row("SELECT 1 FROM books WHERE id = ?1", [id.0], |_| Ok(()))
        .optional()?
        .ok_or(Error::BookNotFound(id.0))
}
