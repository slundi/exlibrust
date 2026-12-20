//! Writing a book's library metadata back into its EPUB file.

use std::{fs, io, path::PathBuf};

use rusqlite::{OptionalExtension, params};

use super::{BookId, Library, import::hash_file, import::to_i64};
use crate::{BookFormat, Error, Limits, Result, epub_write::write_epub_metadata};

impl Library {
    /// Writes the book's metadata (as shown by [`Library::book`]) into the
    /// OPF of its EPUB file, then records the file's new size and hash.
    /// Returns the path of the file.
    ///
    /// In referenced mode this changes the user's original file. A `None`
    /// title or language keeps the file's own (both are required by EPUB);
    /// other empty fields are removed from the file.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use exlibrust_core::{BookId, Library, Limits};
    ///
    /// let mut library = Library::open("/srv/books".as_ref())?;
    /// let path = library.write_metadata_to_file(BookId(1), Limits::default())?;
    /// println!("updated {}", path.display());
    /// # Ok::<(), exlibrust_core::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], [`Error::MetadataNotWritable`] when the book
    /// has no EPUB file, an I/O error when the file is missing,
    /// [`Error::Malformed`] when it cannot be parsed, database errors. The
    /// file is left untouched on error.
    pub fn write_metadata_to_file(&mut self, id: BookId, limits: Limits) -> Result<PathBuf> {
        let book = self.book(id)?;
        let row: Option<(i64, String)> = self
            .connection
            .query_row(
                "SELECT id, path FROM files WHERE book_id = ?1 AND format = ?2 ORDER BY id LIMIT 1",
                params![id.0, BookFormat::Epub.extension()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((file_id, stored)) = row else {
            let path = book
                .files
                .first()
                .map(|file| file.path.clone())
                .unwrap_or_default();
            return Err(Error::MetadataNotWritable(path));
        };
        let path = self.root.join(stored);
        if !path.is_file() {
            return Err(Error::Io(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} is missing", path.display()),
            )));
        }
        write_epub_metadata(&path, &book.metadata, limits)?;
        let size = fs::metadata(&path)?.len();
        let hash = hash_file(&path)?;
        self.connection.execute(
            "UPDATE files SET size = ?1, hash = ?2, missing = 0 WHERE id = ?3",
            params![to_i64(size), hash, file_id],
        )?;
        Ok(path)
    }
}
