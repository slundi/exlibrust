//! Cover thumbnails: decoded, shrunk to a fixed height and stored as JPEG;
//! [`Library::set_cover`] replaces one.

use std::fs;

use image::imageops::FilterType;
use rusqlite::OptionalExtension;

use super::{BookId, Library};
use crate::{Error, Result};

/// JPEG quality of thumbnails (visually lossless at list sizes).
const QUALITY: u8 = 85;

impl Library {
    /// Replaces the cover thumbnail of a book with `image` (any format the
    /// `image` crate decodes, e.g. a cover downloaded from a provider),
    /// shrunk to at most `height` pixels high like the thumbnails made at
    /// import ([`ImportOptions::thumbnail_height`](super::ImportOptions)).
    /// The book's files keep their own cover.
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], [`Error::Image`] when `image` cannot be
    /// decoded (the old thumbnail is kept), database or I/O errors.
    pub fn set_cover(&mut self, id: BookId, image: &[u8], height: u32) -> Result<()> {
        let known: Option<i64> = self
            .connection
            .query_row("SELECT id FROM books WHERE id = ?1", [id.0], |row| {
                row.get(0)
            })
            .optional()?;
        if known.is_none() {
            return Err(Error::BookNotFound(id.0));
        }
        let jpeg = make(image, height).map_err(|error| Error::Image(error.to_string()))?;
        let path = self.cover_file(id);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // Written aside, then renamed: never a half-written thumbnail.
        let partial = path.with_extension("jpg.part");
        fs::write(&partial, jpeg)?;
        fs::rename(&partial, &path)?;
        self.connection
            .execute("UPDATE books SET has_cover = 1 WHERE id = ?1", [id.0])?;
        log::info!("book {id}: cover replaced");
        Ok(())
    }
}

/// A JPEG thumbnail of `image` (any format the `image` crate decodes) at
/// most `height` pixels high, never upscaled: the shrinking used for cover
/// thumbnails, for front-ends that show small pictures (comic page strips).
///
/// # Errors
///
/// [`Error::Image`] when `image` cannot be decoded or the JPEG encoded.
///
/// # Examples
///
/// ```
/// use std::io::Cursor;
///
/// let mut png = Vec::new();
/// image::RgbImage::new(40, 80)
///     .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
///     .unwrap();
/// let jpeg = exlibrust_core::thumbnail_jpeg(&png, 20).unwrap();
/// let small = image::load_from_memory(&jpeg).unwrap();
/// assert_eq!((small.width(), small.height()), (10, 20));
/// ```
pub fn thumbnail_jpeg(image: &[u8], height: u32) -> Result<Vec<u8>> {
    make(image, height).map_err(|error| Error::Image(error.to_string()))
}

/// Builds a JPEG thumbnail at most `height` pixels high (never upscaled).
pub(crate) fn make(cover: &[u8], height: u32) -> std::result::Result<Vec<u8>, image::ImageError> {
    let mut picture = image::load_from_memory(cover)?;
    if picture.height() > height {
        let width = u32::try_from(
            u64::from(picture.width()) * u64::from(height) / u64::from(picture.height()),
        )
        .unwrap_or(u32::MAX)
        .max(1);
        picture = picture.resize_exact(width, height, FilterType::Triangle);
    }
    let mut jpeg = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, QUALITY);
    picture.to_rgb8().write_with_encoder(encoder)?;
    Ok(jpeg)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use image::{DynamicImage, ImageFormat, RgbImage};

    use super::*;

    fn is_jpeg(bytes: &[u8]) -> bool {
        image::guess_format(bytes).is_ok_and(|format| format == ImageFormat::Jpeg)
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        DynamicImage::ImageRgb8(RgbImage::new(width, height))
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn test_make_shrinks_to_height_keeping_ratio() {
        let thumbnail = make(&png(200, 400), 100).unwrap();
        assert!(is_jpeg(&thumbnail));
        let decoded = image::load_from_memory(&thumbnail).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (50, 100));
    }

    #[test]
    fn test_make_never_upscales() {
        let decoded = image::load_from_memory(&make(&png(30, 40), 100).unwrap()).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (30, 40));
    }

    #[test]
    fn test_thumbnail_jpeg_shrinks_and_reports_bad_images() {
        let decoded = image::load_from_memory(&thumbnail_jpeg(&png(60, 90), 30).unwrap()).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (20, 30));
        assert!(matches!(
            thumbnail_jpeg(b"not an image", 30),
            Err(Error::Image(_))
        ));
    }

    #[test]
    fn test_make_rejects_non_images() {
        assert!(make(b"not an image", 100).is_err());
        assert!(!is_jpeg(b"not an image"));
    }
}
