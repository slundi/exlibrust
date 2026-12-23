//! Supported book formats and their detection from file names or content.

use std::{fs::File, io::Read, path::Path};

use crate::{Error, Result};

/// A book container format handled by exlibrust.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "lowercase")
)]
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
    /// Only the name is inspected; the file is not opened. Use
    /// [`BookFormat::detect`] to look at the content.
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

    /// Identifies a format from the first bytes of a file (magic numbers).
    ///
    /// A zip is reported as [`BookFormat::Epub`] only when its first entry is
    /// the uncompressed `mimetype` file required by the EPUB container spec;
    /// any other zip is a [`BookFormat::Cbz`]. Pass at least
    /// [`BookFormat::SNIFF_LEN`] bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::BookFormat;
    ///
    /// assert_eq!(BookFormat::sniff(b"Rar!\x1a\x07\x01\x00"), Some(BookFormat::Cbr));
    /// assert_eq!(BookFormat::sniff(b"%PDF-1.7"), None);
    /// ```
    #[must_use]
    pub fn sniff(header: &[u8]) -> Option<Self> {
        if header.starts_with(b"PK\x03\x04") {
            Some(if has_epub_mimetype(header) {
                Self::Epub
            } else {
                Self::Cbz
            })
        } else if header.starts_with(b"Rar!\x1a\x07") {
            Some(Self::Cbr)
        } else if header.starts_with(b"7z\xbc\xaf\x27\x1c") {
            Some(Self::Cb7)
        } else {
            None
        }
    }

    /// Number of leading bytes [`BookFormat::sniff`] looks at.
    pub const SNIFF_LEN: usize = 128;

    /// Detects the real format of a file from its content.
    ///
    /// Mislabelled files are common (a `.cbr` that is really a zip), so the
    /// extension is only used to recognise an EPUB whose `mimetype` entry is
    /// not first.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if the file cannot be read, [`Error::UnsupportedFormat`]
    /// if the content is not a supported container.
    pub fn detect(path: &Path) -> Result<Self> {
        let mut header = Vec::with_capacity(Self::SNIFF_LEN);
        File::open(path)?
            .take(Self::SNIFF_LEN as u64)
            .read_to_end(&mut header)?;
        match Self::sniff(&header) {
            Some(Self::Cbz) if Self::from_path(path).ok() == Some(Self::Epub) => Ok(Self::Epub),
            Some(format) => Ok(format),
            None => Err(Error::UnsupportedFormat(path.to_path_buf())),
        }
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

/// `true` when the zip local header of the first entry is an uncompressed
/// `mimetype` file containing `application/epub+zip` (EPUB OCF container).
fn has_epub_mimetype(header: &[u8]) -> bool {
    const NAME: &[u8] = b"mimetype";
    const MIME: &[u8] = b"application/epub+zip";
    let read_u16 = |offset: usize| {
        header
            .get(offset..offset + 2)
            .map(|bytes| usize::from(u16::from_le_bytes([bytes[0], bytes[1]])))
    };
    let (Some(name_len), Some(extra_len)) = (read_u16(26), read_u16(28)) else {
        return false;
    };
    let content_start = 30 + name_len + extra_len;
    header.get(30..30 + name_len) == Some(NAME)
        && header.get(content_start..content_start + MIME.len()) == Some(MIME)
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

    /// Zip local file header of a first entry named `name` holding `content`.
    fn zip_header(name: &[u8], extra: &[u8], content: &[u8]) -> Vec<u8> {
        let mut header = b"PK\x03\x04".to_vec();
        header.extend([0; 22]);
        header.extend(u16::try_from(name.len()).unwrap().to_le_bytes());
        header.extend(u16::try_from(extra.len()).unwrap().to_le_bytes());
        header.extend(name);
        header.extend(extra);
        header.extend(content);
        header
    }

    #[test]
    fn test_sniff_zip_with_epub_mimetype_is_epub() {
        let header = zip_header(b"mimetype", b"", b"application/epub+zip");
        assert_eq!(BookFormat::sniff(&header), Some(BookFormat::Epub));
        let with_extra = zip_header(b"mimetype", &[1, 2, 3, 4], b"application/epub+zip");
        assert_eq!(BookFormat::sniff(&with_extra), Some(BookFormat::Epub));
    }

    #[test]
    fn test_sniff_other_zip_is_cbz() {
        assert_eq!(
            BookFormat::sniff(&zip_header(b"001.jpg", b"", b"\xff\xd8")),
            Some(BookFormat::Cbz)
        );
        assert_eq!(
            BookFormat::sniff(&zip_header(b"mimetype", b"", b"text/plain")),
            Some(BookFormat::Cbz)
        );
        // Truncated header: still a zip, not enough bytes to be an EPUB.
        assert_eq!(BookFormat::sniff(b"PK\x03\x04"), Some(BookFormat::Cbz));
    }

    #[test]
    fn test_sniff_rar4_rar5_and_7z() {
        assert_eq!(
            BookFormat::sniff(b"Rar!\x1a\x07\x00"),
            Some(BookFormat::Cbr)
        );
        assert_eq!(
            BookFormat::sniff(b"Rar!\x1a\x07\x01\x00"),
            Some(BookFormat::Cbr)
        );
        assert_eq!(
            BookFormat::sniff(b"7z\xbc\xaf\x27\x1c\x00\x04"),
            Some(BookFormat::Cb7)
        );
        assert_eq!(BookFormat::sniff(b""), None);
        assert_eq!(
            BookFormat::sniff(b"PK\x05\x06"),
            None,
            "empty zip has no pages"
        );
    }

    #[test]
    fn test_detect_missing_file_is_io_error() {
        assert!(matches!(
            BookFormat::detect(Path::new("/nonexistent.cbz")),
            Err(Error::Io(_))
        ));
    }
}
