//! Cover thumbnails: decoded, shrunk to a fixed height and stored as JPEG.

use image::imageops::FilterType;

/// JPEG quality of thumbnails (visually lossless at list sizes).
const QUALITY: u8 = 85;

/// Builds a JPEG thumbnail at most `height` pixels high (never upscaled).
pub(crate) fn make(cover: &[u8], height: u32) -> Result<Vec<u8>, image::ImageError> {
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
    fn test_make_rejects_non_images() {
        assert!(make(b"not an image", 100).is_err());
        assert!(!is_jpeg(b"not an image"));
    }
}
