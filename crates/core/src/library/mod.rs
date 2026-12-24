//! Local book library: SQLite catalogue, import, search, metadata edits and
//! the duplicate finder.
//!
//! A library is a folder:
//! - `.exlibrust/library.db`: the catalogue (SQLite, WAL);
//! - `.exlibrust/covers/<id>.jpg`: cover thumbnails;
//! - in [`LibraryMode::Managed`] only, the book copies, named after the
//!   library's [`Pattern`] (by default
//!   `<author>/[<saga>/][<number> - ]<title>[ (<year>)]`).

mod bulk;
mod devices;
mod duplicates;
mod edit;
mod fields;
mod files;
pub mod form;
mod import;
mod import_check;
mod layout;
mod pattern;
mod reading;
mod rename;
mod schema;
mod signature;
mod store;
mod sync;
pub(crate) mod text;
mod thumbnail;
mod write_back;

use std::{
    fmt, fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub use bulk::{BulkEdit, BulkEditReport, Edit};
pub use devices::{DeviceCopy, SendOutcome};
pub use duplicates::{
    Confidence, CopyCheck, DuplicateCopy, DuplicateGroup, MergeOthers, MergePlan, Quality,
    QualityReason, ScanStage,
};
pub use edit::{AppliedMatch, merge_incoming};
pub use fields::FieldSet;
use files::{remove_empty_parents, remove_if_exists};
pub use import::{
    Duplicate, DuplicateReason, ImportFailure, ImportOptions, ImportProgress, ImportReport,
    ImportStage,
};
pub use import_check::{ImportCheck, Repeated};
pub use pattern::{Pattern, Placeholder};
pub use reading::{Bookmark, BookmarkId, Position, Progress};
pub use rename::{FileRename, RenameOptions};
use rusqlite::{Connection, OptionalExtension};
use store::{delete_orphans, parse_kind, read_book, to_f32};
pub use sync::SyncReport;
pub use thumbnail::thumbnail_jpeg;

use crate::{BookFormat, BookMetadata, Error, MediaKind, Result};

/// Hidden folder holding the catalogue and the cover cache.
pub(crate) const DATA_DIR: &str = ".exlibrust";
const DATABASE: &str = "library.db";
const COVERS: &str = "covers";
const MODE_KEY: &str = "mode";

/// Identifier of a book in a [`Library`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(transparent)
)]
pub struct BookId(pub i64);

impl fmt::Display for BookId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// Where the library keeps book files. Chosen when the library is created.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum LibraryMode {
    /// Imported books are copied into the library folder and renamed when
    /// their metadata changes. Originals are never touched.
    #[default]
    Managed,
    /// Books stay where they are; the library only indexes them.
    Referenced,
}

impl LibraryMode {
    /// Name used in the config file and the database (`managed`, `referenced`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Managed => "managed",
            Self::Referenced => "referenced",
        }
    }

    /// Parses [`LibraryMode::as_str`] back.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        [Self::Managed, Self::Referenced]
            .into_iter()
            .find(|mode| mode.as_str() == value)
    }
}

/// A file of a book.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BookFile {
    /// Absolute path.
    pub path: PathBuf,
    /// Container format.
    pub format: BookFormat,
    /// Size in bytes at import time.
    pub size: u64,
    /// XXH3-128 of the content, hex.
    pub hash: String,
    /// The file was not found by the last [`Library::check_files`].
    pub missing: bool,
    /// The file is a copy owned by the library (managed mode).
    pub managed: bool,
}

/// Everything the library knows about a book.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Book {
    /// Identifier.
    pub id: BookId,
    /// Descriptive metadata.
    pub metadata: BookMetadata,
    /// Book, comic or manga.
    pub media_kind: MediaKind,
    /// Files (one per format).
    pub files: Vec<BookFile>,
    /// Fields protected from automatic updates.
    pub locked: FieldSet,
    /// A cover thumbnail is cached ([`Library::cover_path`]).
    pub has_cover: bool,
    /// Import time, Unix seconds.
    pub added_at: i64,
    /// Last metadata change, Unix seconds.
    pub updated_at: i64,
}

/// One row of a book listing.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BookSummary {
    /// Identifier.
    pub id: BookId,
    /// Title.
    pub title: Option<String>,
    /// Authors in order.
    pub authors: Vec<String>,
    /// Series name.
    pub series: Option<String>,
    /// Position in the series.
    pub series_index: Option<f32>,
    /// BCP 47 language tag.
    pub language: Option<String>,
    /// Book, comic or manga.
    pub media_kind: MediaKind,
    /// Format of the first file.
    pub format: Option<BookFormat>,
    /// At least one file is missing.
    pub missing: bool,
}

/// Sort order of [`Library::books`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum SortKey {
    /// Title, natural order (`Vol 2` before `Vol 10`).
    #[default]
    Title,
    /// First author, then title.
    Author,
    /// Series then position; books without series last.
    Series,
    /// Import time.
    Added,
}

/// Filter and order for [`Library::books`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BookQuery {
    /// Full-text search over title, authors, series, tags and synopsis;
    /// every word must match as a prefix, accents ignored.
    pub search: Option<String>,
    /// Sort key.
    pub sort: SortKey,
    /// Reverse the sort.
    pub descending: bool,
}

/// What [`Library::remove`] does with the files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum RemoveFiles {
    /// Only forget the book; files stay on disk.
    Keep,
    /// Also delete the files. In referenced mode this deletes the originals.
    Delete,
}

/// Result of [`Library::check_files`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileCheck {
    /// Files not found on disk.
    pub missing: Vec<(BookId, PathBuf)>,
    /// Files previously missing that are back.
    pub restored: Vec<(BookId, PathBuf)>,
}

/// An open library.
pub struct Library {
    root: PathBuf,
    mode: LibraryMode,
    pattern: Pattern,
    connection: Connection,
}

impl Library {
    /// Creates a new library in `root` (created if needed).
    ///
    /// # Errors
    ///
    /// [`Error::LibraryExists`] if `root` already holds one, I/O or database
    /// errors.
    pub fn create(root: &Path, mode: LibraryMode) -> Result<Self> {
        if database_path(root).exists() {
            return Err(Error::LibraryExists(root.to_path_buf()));
        }
        fs::create_dir_all(root.join(DATA_DIR).join(COVERS))?;
        let root = fs::canonicalize(root)?;
        let connection = connect(&database_path(&root))?;
        schema::set_setting(&connection, MODE_KEY, mode.as_str())?;
        log::info!("created {} library at {}", mode.as_str(), root.display());
        Ok(Self {
            root,
            mode,
            pattern: Pattern::default(),
            connection,
        })
    }

    /// Opens an existing library, upgrading its schema if needed.
    ///
    /// # Errors
    ///
    /// [`Error::NotALibrary`], [`Error::UnsupportedSchema`], I/O or database
    /// errors.
    pub fn open(root: &Path) -> Result<Self> {
        if !database_path(root).is_file() {
            return Err(Error::NotALibrary(root.to_path_buf()));
        }
        let root = fs::canonicalize(root)?;
        fs::create_dir_all(root.join(DATA_DIR).join(COVERS))?;
        let connection = connect(&database_path(&root))?;
        let mode = schema::setting(&connection, MODE_KEY)?
            .as_deref()
            .and_then(LibraryMode::parse)
            .unwrap_or_default();
        let pattern = rename::stored_pattern(&connection)?;
        Ok(Self {
            root,
            mode,
            pattern,
            connection,
        })
    }

    /// Opens the library in `root`, creating it with `mode` if there is none.
    ///
    /// # Errors
    ///
    /// See [`Library::open`] and [`Library::create`].
    pub fn open_or_create(root: &Path, mode: LibraryMode) -> Result<Self> {
        if database_path(root).exists() {
            Self::open(root)
        } else {
            Self::create(root, mode)
        }
    }

    /// Library folder (absolute).
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Storage mode chosen at creation.
    #[must_use]
    pub fn mode(&self) -> LibraryMode {
        self.mode
    }

    /// Number of books.
    ///
    /// # Errors
    ///
    /// Database errors.
    pub fn count(&self) -> Result<usize> {
        let count: i64 = self
            .connection
            .query_row("SELECT count(*) FROM books", [], |row| row.get(0))?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    /// Lists books, optionally filtered by a full-text search.
    ///
    /// # Errors
    ///
    /// Database errors.
    pub fn books(&self, query: &BookQuery) -> Result<Vec<BookSummary>> {
        let direction = if query.descending { "DESC" } else { "ASC" };
        let order = match query.sort {
            SortKey::Title => format!("coalesce(b.title, '') COLLATE NATSORT {direction}"),
            SortKey::Author => format!(
                "coalesce(first_author, '') COLLATE NATSORT {direction}, coalesce(b.title, '') COLLATE NATSORT"
            ),
            SortKey::Series => format!(
                "b.series IS NULL, b.series COLLATE NATSORT {direction}, b.series_index {direction}, coalesce(b.title, '') COLLATE NATSORT"
            ),
            SortKey::Added => format!("b.added_at {direction}"),
        };
        let search = query.search.as_deref().and_then(text::fts_query);
        let filter = if search.is_some() {
            "WHERE b.id IN (SELECT rowid FROM books_fts WHERE books_fts MATCH ?1)"
        } else {
            ""
        };
        let sql = format!(
            "SELECT b.id, b.title, b.series, b.series_index, b.media_kind, b.language,
                (SELECT group_concat(a.name, char(31) ORDER BY link.position)
                   FROM book_authors link JOIN authors a ON a.id = link.author_id
                  WHERE link.book_id = b.id) AS authors,
                (SELECT a.name FROM book_authors link JOIN authors a ON a.id = link.author_id
                  WHERE link.book_id = b.id ORDER BY link.position LIMIT 1) AS first_author,
                (SELECT f.format FROM files f WHERE f.book_id = b.id ORDER BY f.id LIMIT 1),
                EXISTS (SELECT 1 FROM files f WHERE f.book_id = b.id AND f.missing)
             FROM books b {filter} ORDER BY {order}, b.id"
        );
        let mut statement = self.connection.prepare(&sql)?;
        let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<BookSummary> {
            let authors: Option<String> = row.get(6)?;
            let format: Option<String> = row.get(8)?;
            Ok(BookSummary {
                id: BookId(row.get(0)?),
                title: row.get(1)?,
                series: row.get(2)?,
                series_index: row.get::<_, Option<f64>>(3)?.map(to_f32),
                language: row.get(5)?,
                media_kind: parse_kind(&row.get::<_, String>(4)?),
                authors: authors
                    .map(|joined| joined.split('\u{1f}').map(str::to_owned).collect())
                    .unwrap_or_default(),
                format: format.as_deref().and_then(BookFormat::from_extension),
                missing: row.get(9)?,
            })
        };
        let rows: rusqlite::Result<Vec<BookSummary>> = match &search {
            Some(search) => statement.query_map([search], map_row)?.collect(),
            None => statement.query_map([], map_row)?.collect(),
        };
        Ok(rows?)
    }

    /// Full details of a book.
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], database errors.
    pub fn book(&self, id: BookId) -> Result<Book> {
        read_book(&self.connection, &self.root, id)
    }

    /// Cached cover thumbnail (JPEG), if any.
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], database errors.
    pub fn cover_path(&self, id: BookId) -> Result<Option<PathBuf>> {
        let has_cover: bool = self
            .connection
            .query_row("SELECT has_cover FROM books WHERE id = ?1", [id.0], |row| {
                row.get(0)
            })
            .optional()?
            .ok_or(Error::BookNotFound(id.0))?;
        Ok(has_cover.then(|| self.cover_file(id)))
    }

    /// Removes a book from the catalogue, and its files if asked to.
    ///
    /// The catalogue is updated first, so a failure to delete a file leaves
    /// an orphan file rather than a book pointing to nothing.
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], database or I/O errors.
    pub fn remove(&mut self, id: BookId, files: RemoveFiles) -> Result<()> {
        let book = self.book(id)?;
        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM books WHERE id = ?1", [id.0])?;
        transaction.execute("DELETE FROM books_fts WHERE rowid = ?1", [id.0])?;
        delete_orphans(&transaction)?;
        transaction.commit()?;

        remove_if_exists(&self.cover_file(id))?;
        if files == RemoveFiles::Delete {
            for file in &book.files {
                remove_if_exists(&file.path)?;
                if file.managed {
                    remove_empty_parents(&self.root, &file.path);
                }
            }
        }
        Ok(())
    }

    fn cover_file(&self, id: BookId) -> PathBuf {
        cover_file(&self.root, id)
    }
}

/// Cached cover thumbnail of a book in the library at `root`.
fn cover_file(root: &Path, id: BookId) -> PathBuf {
    root.join(DATA_DIR).join(COVERS).join(format!("{id}.jpg"))
}

impl fmt::Debug for Library {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Library")
            .field("root", &self.root)
            .field("mode", &self.mode)
            .field("pattern", &self.pattern.as_str())
            .finish_non_exhaustive()
    }
}

fn database_path(root: &Path) -> PathBuf {
    root.join(DATA_DIR).join(DATABASE)
}

fn connect(path: &Path) -> Result<Connection> {
    let mut connection = Connection::open(path)?;
    schema::configure(&connection)?;
    schema::migrate(&mut connection)?;
    Ok(connection)
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

pub(crate) fn path_str(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| Error::InvalidPath(path.to_path_buf()))
}

#[cfg(test)]
mod tests {
    use super::{store::kind_str, *};

    #[test]
    fn test_library_mode_round_trip() {
        for mode in [LibraryMode::Managed, LibraryMode::Referenced] {
            assert_eq!(LibraryMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(LibraryMode::parse("other"), None);
        assert_eq!(LibraryMode::default(), LibraryMode::Managed);
    }

    #[test]
    fn test_media_kind_round_trip() {
        for kind in [MediaKind::Book, MediaKind::Comic, MediaKind::Manga] {
            assert_eq!(parse_kind(kind_str(kind)), kind);
        }
        assert_eq!(parse_kind("garbage"), MediaKind::Book);
    }

    #[test]
    fn test_book_id_display() {
        assert_eq!(BookId(42).to_string(), "42");
    }
}
