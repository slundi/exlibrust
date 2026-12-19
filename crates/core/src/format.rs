//! Supported book formats and detection from file names.

use std::path::Path;

use crate::{Error, Result};

/// A book container format handled by exlibrust.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BookFormat {
    /// EPUB 2/3 e-book (zip container with OPF metadata).
    Epub,
    /// Comic book archive, zip.
    Cbz,
    /// Comic book archive, RAR.
    Cbr,
    /// Comic book archive, 7-Zip.
    Cb7,
}

impl BookFormat {
    /// Every supported format, in display order.
    pub const ALL: [Self; 4] = [Self::Epub, Self::Cbz, Self::Cbr, Self::Cb7];

    /// Returns the format matching a file extension (without the dot),
    /// case-insensitively.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::BookFormat;
    ///
    /// assert_eq!(BookFormat::from_extension("CBZ"), Some(BookFormat::Cbz));
    /// assert_eq!(BookFormat::from_extension("pdf"), None);
    /// ```
    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|format| format.extension().eq_ignore_ascii_case(extension))
    }

    /// Detects the format of a file from its extension.
    ///
    /// Only the name is inspected; the file is not opened. Content sniffing
    /// (e.g. a `.cbr` that is really a zip) is done by the format readers.
    ///
    /// # Errors
    ///
    /// Returns [`Error::UnsupportedFormat`] when the path has no extension or
    /// an unknown one.
    pub fn from_path(path: &Path) -> Result<Self> {
        path.extension()
            .and_then(|extension| extension.to_str())
            .and_then(Self::from_extension)
            .ok_or_else(|| Error::UnsupportedFormat(path.to_path_buf()))
    }

    /// Canonical lowercase file extension, without the dot.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Epub => "epub",
            Self::Cbz => "cbz",
            Self::Cbr => "cbr",
            Self::Cb7 => "cb7",
        }
    }

    /// MIME type used when sending the file to a device or by e-mail.
    #[must_use]
    pub const fn mime_type(self) -> &'static str {
        match self {
            Self::Epub => "application/epub+zip",
            Self::Cbz => "application/vnd.comicbook+zip",
            Self::Cbr => "application/vnd.comicbook-rar",
            Self::Cb7 => "application/x-cb7",
        }
    }

    /// `true` for image-based comic/manga archives, `false` for reflowable text.
    #[must_use]
    pub const fn is_comic(self) -> bool {
        matches!(self, Self::Cbz | Self::Cbr | Self::Cb7)
    }
}

impl std::fmt::Display for BookFormat {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.extension())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_from_extension_is_case_insensitive() {
        assert_eq!(BookFormat::from_extension("EpUb"), Some(BookFormat::Epub));
        assert_eq!(BookFormat::from_extension("cb7"), Some(BookFormat::Cb7));
    }

    #[test]
    fn test_from_extension_unknown_returns_none() {
        assert_eq!(BookFormat::from_extension("mobi"), None);
        assert_eq!(BookFormat::from_extension(""), None);
    }

    #[test]
    fn test_from_path_detects_every_format() {
        for format in BookFormat::ALL {
            let path = format!("/library/Some Book.{}", format.extension().to_uppercase());
            assert_eq!(BookFormat::from_path(Path::new(&path)).ok(), Some(format));
        }
    }

    #[test]
    fn test_from_path_without_extension_returns_error() {
        let result = BookFormat::from_path(Path::new("/library/README"));
        assert!(matches!(result, Err(Error::UnsupportedFormat(path)) if path.ends_with("README")));
    }

    #[test]
    fn test_is_comic_only_for_archives() {
        assert!(!BookFormat::Epub.is_comic());
        assert!(BookFormat::Cbz.is_comic());
        assert!(BookFormat::Cbr.is_comic());
        assert!(BookFormat::Cb7.is_comic());
    }

    #[test]
    fn test_mime_type_and_display() {
        assert_eq!(BookFormat::Epub.mime_type(), "application/epub+zip");
        assert_eq!(BookFormat::Cbz.mime_type(), "application/vnd.comicbook+zip");
        assert_eq!(BookFormat::Cbr.mime_type(), "application/vnd.comicbook-rar");
        assert_eq!(BookFormat::Cb7.mime_type(), "application/x-cb7");
        assert_eq!(BookFormat::Cbr.to_string(), "cbr");
    }
}
