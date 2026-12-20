//! Comic book archives (CBZ, CBR, CB7): pages, cover and `ComicInfo.xml`.

use std::path::{Path, PathBuf};

use crate::{
    BookFormat, BookMetadata, BookRecord, Cover, Error, Limits, MediaKind, Result,
    archive::{Archive, Entry},
    comic_info::{ComicInfo, ReadingDirection},
    sort::natural_cmp,
};

/// File name of the embedded metadata, matched case-insensitively.
const COMIC_INFO: &str = "comicinfo.xml";

/// One decoded-from-archive (still encoded as an image file) comic page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// Entry name inside the archive.
    pub name: String,
    /// MIME type guessed from the extension (e.g. `image/jpeg`).
    pub media_type: &'static str,
    /// Encoded image bytes.
    pub data: Vec<u8>,
}

/// A comic or manga archive opened for reading.
///
/// Opening lists the pages and reads `ComicInfo.xml`; each page read
/// re-opens the archive, so the record holds no file handle and is
/// `Send + Sync`.
#[derive(Debug, Clone)]
pub struct ComicRecord {
    path: PathBuf,
    format: BookFormat,
    limits: Limits,
    pages: Vec<String>,
    info: Option<ComicInfo>,
}

impl ComicRecord {
    /// Opens a comic archive with the default [`Limits`].
    ///
    /// # Errors
    ///
    /// See [`ComicRecord::open_with_limits`].
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with_limits(path, Limits::default())
    }

    /// Opens a comic archive. The container is detected from the content, so
    /// a zip named `.cbr` works.
    ///
    /// A missing or malformed `ComicInfo.xml` is not an error: it is logged
    /// and the record simply has no embedded metadata.
    ///
    /// # Errors
    ///
    /// [`Error::Io`], [`Error::UnsupportedFormat`], [`Error::Malformed`],
    /// [`Error::LimitExceeded`], or [`Error::FeatureDisabled`] for CBR when
    /// the `cbr` feature is off.
    pub fn open_with_limits(path: &Path, limits: Limits) -> Result<Self> {
        let format = match BookFormat::detect(path)? {
            // An EPUB is a zip too; read it as plain images if asked to.
            BookFormat::Epub => BookFormat::Cbz,
            format => format,
        };
        let mut archive = Archive::open(path, format, limits)?;

        let mut pages: Vec<String> = archive
            .entries()
            .iter()
            .filter(|entry| !is_junk(&entry.name) && image_media_type(&entry.name).is_some())
            .map(|entry| entry.name.clone())
            .collect();
        pages.sort_by(|left, right| natural_cmp(left, right));

        let info = find_comic_info(archive.entries())
            .map(str::to_owned)
            .and_then(|name| read_comic_info(&mut archive, &name, limits));

        Ok(Self {
            path: path.to_path_buf(),
            format,
            limits,
            pages,
            info,
        })
    }

    /// Number of pages.
    #[must_use]
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Page entry names, in reading order (natural sort, so `2.jpg` comes
    /// before `10.jpg`).
    #[must_use]
    pub fn page_names(&self) -> &[String] {
        &self.pages
    }

    /// Reads page `index` (0-based).
    ///
    /// # Errors
    ///
    /// [`Error::PageOutOfRange`], or any archive error.
    pub fn read_page(&self, index: usize) -> Result<Page> {
        let name = self.pages.get(index).ok_or(Error::PageOutOfRange {
            index,
            count: self.pages.len(),
        })?;
        let data = Archive::open(&self.path, self.format, self.limits)?.read_entry(name)?;
        Ok(Page {
            name: name.clone(),
            media_type: image_media_type(name).unwrap_or("application/octet-stream"),
            data,
        })
    }

    /// Reading direction from `ComicInfo.xml` (`Manga=YesAndRightToLeft`).
    #[must_use]
    pub fn reading_direction(&self) -> ReadingDirection {
        self.info
            .as_ref()
            .map(ComicInfo::reading_direction)
            .unwrap_or_default()
    }
}

impl BookRecord for ComicRecord {
    fn path(&self) -> &Path {
        &self.path
    }

    /// The real container, which may differ from the extension.
    fn format(&self) -> BookFormat {
        self.format
    }

    fn media_kind(&self) -> MediaKind {
        self.info
            .as_ref()
            .map_or(MediaKind::Comic, ComicInfo::media_kind)
    }

    fn metadata(&self) -> Result<BookMetadata> {
        Ok(self
            .info
            .as_ref()
            .map(ComicInfo::to_metadata)
            .unwrap_or_default())
    }

    /// The first page.
    fn cover(&self) -> Result<Option<Cover>> {
        if self.pages.is_empty() {
            return Ok(None);
        }
        let page = self.read_page(0)?;
        Ok(Some(Cover {
            media_type: page.media_type.to_owned(),
            data: page.data,
        }))
    }
}

/// Image MIME type from the file extension, `None` for non-images.
pub(crate) fn image_media_type(name: &str) -> Option<&'static str> {
    let extension = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match extension.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        _ => return None,
    })
}

/// macOS resource forks, hidden files and folders (`.DS_Store`, `._001.jpg`)
/// and parent-directory components (`../evil.jpg`). A `./` prefix is fine.
fn is_junk(name: &str) -> bool {
    name.split('/').any(|component| {
        component == "__MACOSX" || (component.starts_with('.') && component != ".")
    })
}

/// `ComicInfo.xml`, preferring the shallowest one (the spec puts it at the root).
pub(crate) fn find_comic_info(entries: &[Entry]) -> Option<&str> {
    entries
        .iter()
        .map(|entry| entry.name.as_str())
        .filter(|name| !is_junk(name))
        .filter(|name| {
            name.rsplit('/')
                .next()
                .is_some_and(|file| file.eq_ignore_ascii_case(COMIC_INFO))
        })
        .min_by_key(|name| name.matches('/').count())
}

fn read_comic_info(archive: &mut Archive, name: &str, limits: Limits) -> Option<ComicInfo> {
    let parsed = archive
        .read(name, limits.max_metadata_size)
        .map_err(|error| error.to_string())
        .and_then(|bytes| {
            ComicInfo::parse(&String::from_utf8_lossy(&bytes)).map_err(|error| error.to_string())
        });
    match parsed {
        Ok(info) => Some(info),
        Err(error) => {
            log::warn!("ignoring {name}: {error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_image_media_type_by_extension() {
        assert_eq!(image_media_type("a/B.JPG"), Some("image/jpeg"));
        assert_eq!(image_media_type("x.jpeg"), Some("image/jpeg"));
        assert_eq!(image_media_type("x.png"), Some("image/png"));
        assert_eq!(image_media_type("x.webp"), Some("image/webp"));
        assert_eq!(image_media_type("x.gif"), Some("image/gif"));
        assert_eq!(image_media_type("x.avif"), Some("image/avif"));
        assert_eq!(image_media_type("x.bmp"), Some("image/bmp"));
        assert_eq!(image_media_type("ComicInfo.xml"), None);
        assert_eq!(image_media_type("noextension"), None);
    }

    #[test]
    fn test_is_junk_detects_hidden_and_macos_entries() {
        assert!(is_junk("__MACOSX/._001.jpg"));
        assert!(is_junk("chapter/.DS_Store"));
        assert!(is_junk(".hidden/001.jpg"));
        assert!(is_junk("../001.jpg"));
        assert!(!is_junk("chapter 1/001.jpg"));
        assert!(!is_junk("./001.jpg"));
    }

    #[test]
    fn test_find_comic_info_prefers_root() {
        let entries = [
            Entry::new("extra/ComicInfo.xml", 1),
            Entry::new(r"comicinfo.XML", 1),
            Entry::new("__MACOSX/ComicInfo.xml", 1),
        ];
        assert_eq!(find_comic_info(&entries), Some("comicinfo.XML"));
        assert_eq!(find_comic_info(&entries[2..]), None);
    }
}
