//! The [`BookRecord`] trait implemented by every format reader, and
//! [`open`] to read any supported file.

use std::path::Path;

use crate::{BookFormat, BookMetadata, ComicRecord, Cover, EpubRecord, Limits, MediaKind, Result};

/// A book file opened by a format reader.
///
/// Implementations read lazily: opening a record must stay cheap so a whole
/// library can be scanned, and the heavy work (decompressing pages, decoding
/// images) happens in the reader-specific APIs.
pub trait BookRecord {
    /// Path of the underlying file.
    fn path(&self) -> &Path;

    /// Container format of the file, detected from its content.
    fn format(&self) -> BookFormat;

    /// Kind of media, used to pick online metadata providers.
    fn media_kind(&self) -> MediaKind;

    /// Metadata embedded in the file (OPF for EPUB, `ComicInfo.xml` for
    /// comic archives). Missing fields are left empty.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be read.
    fn metadata(&self) -> Result<BookMetadata>;

    /// Cover image: the declared cover for EPUB, the first page (in natural
    /// sort order) for comic archives.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be read.
    fn cover(&self) -> Result<Option<Cover>>;
}

/// Any supported book, as returned by [`open`].
#[derive(Debug)]
#[non_exhaustive]
pub enum AnyRecord {
    /// An EPUB e-book (boxed: the `rbook` document is large).
    Epub(Box<EpubRecord>),
    /// A CBZ, CBR or CB7 comic.
    Comic(ComicRecord),
}

/// Opens any supported book with the default [`Limits`], choosing the reader
/// from the file content (not its extension).
///
/// # Examples
///
/// ```no_run
/// use exlibrust_core::{BookRecord, open};
///
/// let book = open("Berserk 01.cbr".as_ref())?;
/// println!("{:?} by {:?}", book.metadata()?.title, book.metadata()?.authors);
/// # Ok::<(), exlibrust_core::Error>(())
/// ```
///
/// # Errors
///
/// See [`open_with_limits`].
pub fn open(path: &Path) -> Result<AnyRecord> {
    open_with_limits(path, Limits::default())
}

/// Opens any supported book with explicit [`Limits`].
///
/// # Errors
///
/// [`Error::Io`](crate::Error::Io) if the file cannot be read,
/// [`Error::UnsupportedFormat`](crate::Error::UnsupportedFormat) for unknown
/// content, and the reader errors of [`EpubRecord`] / [`ComicRecord`].
pub fn open_with_limits(path: &Path, limits: Limits) -> Result<AnyRecord> {
    Ok(match BookFormat::detect(path)? {
        BookFormat::Epub => AnyRecord::Epub(Box::new(EpubRecord::open_with_limits(path, limits)?)),
        BookFormat::Cbz | BookFormat::Cbr | BookFormat::Cb7 => {
            AnyRecord::Comic(ComicRecord::open_with_limits(path, limits)?)
        }
    })
}

impl AnyRecord {
    fn inner(&self) -> &dyn BookRecord {
        match self {
            Self::Epub(record) => record.as_ref(),
            Self::Comic(record) => record,
        }
    }
}

impl BookRecord for AnyRecord {
    fn path(&self) -> &Path {
        self.inner().path()
    }

    fn format(&self) -> BookFormat {
        self.inner().format()
    }

    fn media_kind(&self) -> MediaKind {
        self.inner().media_kind()
    }

    fn metadata(&self) -> Result<BookMetadata> {
        self.inner().metadata()
    }

    fn cover(&self) -> Result<Option<Cover>> {
        self.inner().cover()
    }
}
