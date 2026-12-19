//! The [`BookRecord`] trait implemented by every format reader
//! (EPUB, CBZ, CBR, CB7).

use std::path::Path;

use crate::{BookFormat, BookMetadata, Cover, Result};

/// A book file opened by a format reader.
///
/// Implementations read lazily: opening a record must stay cheap so a whole
/// library can be scanned, and the heavy work (decompressing pages, decoding
/// images) happens in the reader-specific APIs.
pub trait BookRecord {
    /// Path of the underlying file.
    fn path(&self) -> &Path;

    /// Container format of the file.
    fn format(&self) -> BookFormat;

    /// Metadata embedded in the file (OPF for EPUB, `ComicInfo.xml` for
    /// comic archives). Missing fields are left empty.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be read or its metadata is malformed.
    fn metadata(&self) -> Result<BookMetadata>;

    /// Cover image: the declared cover for EPUB, the first page (in natural
    /// sort order) for comic archives.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be read.
    fn cover(&self) -> Result<Option<Cover>>;
}
