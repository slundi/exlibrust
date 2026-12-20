//! SQL helpers: reading and writing book rows, authors, tags and the
//! full-text index.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::{Book, BookFile, BookId, FieldSet, now, text};
use crate::{BookFormat, BookMetadata, Error, Isbn, MediaKind, Result};

pub(crate) const fn kind_str(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Book => "book",
        MediaKind::Comic => "comic",
        MediaKind::Manga => "manga",
    }
}

pub(crate) fn parse_kind(value: &str) -> MediaKind {
    match value {
        "comic" => MediaKind::Comic,
        "manga" => MediaKind::Manga,
        _ => MediaKind::Book,
    }
}

#[allow(clippy::cast_possible_truncation)] // series positions are small numbers
pub(crate) fn to_f32(value: f64) -> f32 {
    value as f32
}

pub(crate) fn locked_fields(connection: &Connection, id: BookId) -> Result<FieldSet> {
    connection
        .query_row("SELECT locked FROM books WHERE id = ?1", [id.0], |row| {
            row.get::<_, u16>(0)
        })
        .optional()?
        .map(FieldSet::from_bits)
        .ok_or(Error::BookNotFound(id.0))
}

pub(crate) fn read_book(connection: &Connection, root: &Path, id: BookId) -> Result<Book> {
    let mut book = connection
        .query_row(
            "SELECT title, synopsis, isbn, language, publisher, series, series_index,
                    media_kind, locked, has_cover, added_at, updated_at, year
               FROM books WHERE id = ?1",
            [id.0],
            |row| {
                Ok(Book {
                    id,
                    metadata: BookMetadata {
                        title: row.get(0)?,
                        synopsis: row.get(1)?,
                        isbn: row
                            .get::<_, Option<String>>(2)?
                            .and_then(|isbn| Isbn::parse(&isbn).ok()),
                        language: row.get(3)?,
                        publisher: row.get(4)?,
                        series: row.get(5)?,
                        series_index: row.get::<_, Option<f64>>(6)?.map(to_f32),
                        year: row.get(12)?,
                        ..Default::default()
                    },
                    media_kind: parse_kind(&row.get::<_, String>(7)?),
                    locked: FieldSet::from_bits(row.get(8)?),
                    has_cover: row.get(9)?,
                    added_at: row.get(10)?,
                    updated_at: row.get(11)?,
                    files: Vec::new(),
                })
            },
        )
        .optional()?
        .ok_or(Error::BookNotFound(id.0))?;
    book.metadata.authors = names(
        connection,
        "SELECT a.name FROM book_authors link JOIN authors a ON a.id = link.author_id
          WHERE link.book_id = ?1 ORDER BY link.position",
        id,
    )?;
    book.metadata.tags = names(
        connection,
        "SELECT t.name FROM book_tags link JOIN tags t ON t.id = link.tag_id
          WHERE link.book_id = ?1 ORDER BY link.position",
        id,
    )?;
    book.files = connection
        .prepare(
            "SELECT path, format, size, hash, missing FROM files WHERE book_id = ?1 ORDER BY id",
        )?
        .query_map([id.0], |row| {
            let stored: String = row.get(0)?;
            let format: String = row.get(1)?;
            Ok(BookFile {
                managed: Path::new(&stored).is_relative(),
                path: root.join(&stored),
                format: BookFormat::from_extension(&format).unwrap_or(BookFormat::Epub),
                size: super::import::from_i64(row.get(2)?),
                hash: row.get(3)?,
                missing: row.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(book)
}

fn names(connection: &Connection, sql: &str, id: BookId) -> Result<Vec<String>> {
    Ok(connection
        .prepare_cached(sql)?
        .query_map([id.0], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Writes every metadata column, author and tag of an existing book row and
/// refreshes its full-text entry. `cleanup` removes authors/tags no longer
/// used by any book (skipped during import, where nothing is unlinked).
pub(crate) fn write_metadata(
    transaction: &Transaction<'_>,
    id: BookId,
    metadata: &BookMetadata,
    cleanup: bool,
) -> Result<()> {
    let key = text::match_key(
        metadata.title.as_deref(),
        metadata.authors.first().map(String::as_str),
    );
    let updated = transaction.execute(
        "UPDATE books SET title = ?1, synopsis = ?2, isbn = ?3, language = ?4, publisher = ?5,
                series = ?6, series_index = ?7, match_key = ?8, updated_at = ?9, year = ?10
          WHERE id = ?11",
        params![
            metadata.title,
            metadata.synopsis,
            metadata.isbn.as_ref().map(Isbn::as_isbn13),
            metadata.language,
            metadata.publisher,
            metadata.series,
            metadata.series_index.map(f64::from),
            key,
            now(),
            metadata.year,
            id.0,
        ],
    )?;
    if updated == 0 {
        return Err(Error::BookNotFound(id.0));
    }
    link_names(
        transaction,
        id,
        "authors",
        "book_authors",
        "author_id",
        &metadata.authors,
    )?;
    link_names(
        transaction,
        id,
        "tags",
        "book_tags",
        "tag_id",
        &metadata.tags,
    )?;
    if cleanup {
        delete_orphans(transaction)?;
    }
    transaction.execute("DELETE FROM books_fts WHERE rowid = ?1", [id.0])?;
    transaction.execute(
        "INSERT INTO books_fts (rowid, title, authors, series, tags, synopsis) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            id.0,
            metadata.title,
            metadata.authors.join(" "),
            metadata.series,
            metadata.tags.join(" "),
            metadata.synopsis,
        ],
    )?;
    Ok(())
}

/// Replaces the authors (or tags) of a book, creating missing names.
/// Table names are compile-time constants, never user input.
fn link_names(
    transaction: &Transaction<'_>,
    id: BookId,
    table: &str,
    link: &str,
    column: &str,
    values: &[String],
) -> Result<()> {
    transaction.execute(&format!("DELETE FROM {link} WHERE book_id = ?1"), [id.0])?;
    let mut upsert = transaction.prepare_cached(&format!(
        "INSERT INTO {table} (name) VALUES (?1) ON CONFLICT (name) DO UPDATE SET name = name RETURNING id"
    ))?;
    let mut insert = transaction.prepare_cached(&format!(
        "INSERT OR IGNORE INTO {link} (book_id, {column}, position) VALUES (?1, ?2, ?3)"
    ))?;
    for (position, value) in values
        .iter()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .enumerate()
    {
        let name_id: i64 = upsert.query_row([value], |row| row.get(0))?;
        insert.execute(params![
            id.0,
            name_id,
            i64::try_from(position).unwrap_or(i64::MAX)
        ])?;
    }
    Ok(())
}

pub(crate) fn delete_orphans(transaction: &Transaction<'_>) -> Result<()> {
    transaction.execute_batch(
        "DELETE FROM authors WHERE NOT EXISTS (SELECT 1 FROM book_authors WHERE author_id = authors.id);
         DELETE FROM tags WHERE NOT EXISTS (SELECT 1 FROM book_tags WHERE tag_id = tags.id);",
    )?;
    Ok(())
}
