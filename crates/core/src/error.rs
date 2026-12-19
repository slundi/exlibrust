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

    /// Underlying I/O failure.
    #[error(transparent)]
    Io(#[from] std::io::Error),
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
    fn test_io_error_converts_with_question_mark() {
        fn fails() -> Result<()> {
            Err(std::io::Error::other("disk full"))?
        }
        assert!(matches!(fails(), Err(Error::Io(_))));
    }
}
