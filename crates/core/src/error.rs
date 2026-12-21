//! Error type shared by every module of the core library.

use std::path::PathBuf;

/// Convenience alias for results returned by this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Errors returned by the core library.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The file extension does not match any supported format.
    #[error("unsupported format: {}", .0.display())]
    UnsupportedFormat(PathBuf),

    /// The string is not a valid ISBN-10 or ISBN-13.
    #[error("invalid ISBN: {0:?}")]
    InvalidIsbn(String),

    /// An online metadata provider failed or returned unusable data.
    #[error("{provider}: {message}")]
    Provider {
        /// Name of the provider (e.g. `"openlibrary"`).
        provider: &'static str,
        /// Human-readable cause.
        message: String,
    },

    /// An HTTP request to an online provider failed: network error, timeout,
    /// error status after the retries, or an oversized answer.
    #[error("{provider}: {message}")]
    Http {
        /// Name of the provider (e.g. `"openlibrary"`).
        provider: &'static str,
        /// Last HTTP status received, `None` when no answer came.
        status: Option<u16>,
        /// Human-readable cause.
        message: String,
    },

    /// Offline mode is on and the cache holds no answer for the request.
    #[error("{0}: offline, and no cached answer")]
    Offline(&'static str),

    /// The file could not be parsed (corrupt archive, invalid EPUB, encrypted
    /// entry…). `message` comes from the underlying reader.
    #[error("malformed {}: {message}", path.display())]
    Malformed {
        /// File being read.
        path: PathBuf,
        /// Human-readable cause.
        message: String,
    },

    /// The file exceeds one of the configured [`Limits`](crate::Limits);
    /// usually a sign of a hostile file (zip bomb).
    #[error("{}: {what} exceeds the limit ({actual} > {max})", path.display())]
    LimitExceeded {
        /// File being read.
        path: PathBuf,
        /// Which limit (e.g. `"entry count"`).
        what: &'static str,
        /// Value found in the file.
        actual: u64,
        /// Configured maximum.
        max: u64,
    },

    /// A page index past the end of a comic.
    #[error("page {index} out of range (the comic has {count} pages)")]
    PageOutOfRange {
        /// Requested page index (0-based).
        index: usize,
        /// Number of pages.
        count: usize,
    },

    /// The format is recognised but support for it was compiled out.
    #[error("{}: support for this format is disabled (cargo feature `{feature}`)", path.display())]
    FeatureDisabled {
        /// File being read.
        path: PathBuf,
        /// Cargo feature that enables it.
        feature: &'static str,
    },

    /// No library at this location (missing database).
    #[error("no library at {}", .0.display())]
    NotALibrary(PathBuf),

    /// A library already exists at this location.
    #[error("a library already exists at {}", .0.display())]
    LibraryExists(PathBuf),

    /// The database was written by a newer exlibrust.
    #[error("library schema version {found} is newer than supported version {supported}")]
    UnsupportedSchema {
        /// Version found in the database.
        found: i64,
        /// Highest version this build understands.
        supported: i64,
    },

    /// No book with this id in the library.
    #[error("no book with id {0}")]
    BookNotFound(i64),

    /// The path cannot be stored (not valid UTF-8).
    #[error("path is not valid UTF-8: {}", .0.display())]
    InvalidPath(PathBuf),

    /// SQLite failure.
    #[error("database error: {0}")]
    Database(String),

    /// Invalid configuration file; the message includes `line:column`.
    #[error("invalid configuration: {0}")]
    Config(String),

    /// An image could not be decoded or encoded.
    #[error("image error: {0}")]
    Image(String),

    /// The reader opens neither the book's format nor a format it can be
    /// rebuilt as.
    #[error("{device} cannot open {format} books")]
    UnsupportedOnDevice {
        /// Device profile name.
        device: String,
        /// Book format (file extension).
        format: &'static str,
    },

    /// The reader has no room left for the book.
    #[error("not enough space on {device} ({needed} bytes needed)")]
    DeviceFull {
        /// Device label.
        device: String,
        /// Size of the file being copied.
        needed: u64,
    },

    /// The rename pattern cannot be parsed; the message gives the column.
    #[error("invalid rename pattern: {0}")]
    InvalidPattern(String),

    /// Merging would give a book two files of the same format.
    #[error("book {book} already has a file in {format} format")]
    FormatConflict {
        /// Book receiving the files.
        book: i64,
        /// Format held twice (file extension).
        format: &'static str,
    },

    /// Metadata can only be written into EPUB files.
    #[error("{}: metadata can only be written into EPUB files", .0.display())]
    MetadataNotWritable(PathBuf),

    /// Underlying I/O failure.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

// Kept out of the public type so a rusqlite upgrade is not a breaking change.
impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error.to_string())
    }
}

impl Error {
    /// Builds an [`Error::Malformed`] from any displayable reader error.
    pub(crate) fn malformed(path: &std::path::Path, cause: impl std::fmt::Display) -> Self {
        Self::Malformed {
            path: path.to_path_buf(),
            message: cause.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_display_unsupported_format_shows_path() {
        let error = Error::UnsupportedFormat(PathBuf::from("book.pdf"));
        assert_eq!(error.to_string(), "unsupported format: book.pdf");
    }

    #[test]
    fn test_display_provider_prefixes_provider_name() {
        let error = Error::Provider {
            provider: "anilist",
            message: "rate limited".into(),
        };
        assert_eq!(error.to_string(), "anilist: rate limited");
    }

    #[test]
    fn test_display_device_errors_name_the_device() {
        let unsupported = Error::UnsupportedOnDevice {
            device: "kindle".into(),
            format: "epub",
        };
        assert_eq!(unsupported.to_string(), "kindle cannot open epub books");
        let full = Error::DeviceFull {
            device: "KOBOeReader".into(),
            needed: 1024,
        };
        assert_eq!(
            full.to_string(),
            "not enough space on KOBOeReader (1024 bytes needed)"
        );
        assert_eq!(Error::Image("bad".into()).to_string(), "image error: bad");
        assert_eq!(
            Error::MetadataNotWritable(PathBuf::from("a.cbz")).to_string(),
            "a.cbz: metadata can only be written into EPUB files"
        );
    }

    #[test]
    fn test_display_http_errors_name_the_provider() {
        let error = Error::Http {
            provider: "jikan",
            status: Some(503),
            message: "HTTP 503 Service Unavailable after 4 attempts".into(),
        };
        assert_eq!(
            error.to_string(),
            "jikan: HTTP 503 Service Unavailable after 4 attempts"
        );
        assert_eq!(
            Error::Offline("anilist").to_string(),
            "anilist: offline, and no cached answer"
        );
    }

    #[test]
    fn test_display_invalid_pattern_keeps_the_message() {
        assert_eq!(
            Error::InvalidPattern("column 1: unclosed `<`".into()).to_string(),
            "invalid rename pattern: column 1: unclosed `<`"
        );
    }

    #[test]
    fn test_display_format_conflict_names_book_and_format() {
        let error = Error::FormatConflict {
            book: 7,
            format: "epub",
        };
        assert_eq!(
            error.to_string(),
            "book 7 already has a file in epub format"
        );
    }

    #[test]
    fn test_io_error_converts_with_question_mark() {
        fn fails() -> Result<()> {
            Err(std::io::Error::other("disk full"))?
        }
        assert!(matches!(fails(), Err(Error::Io(_))));
    }
}
