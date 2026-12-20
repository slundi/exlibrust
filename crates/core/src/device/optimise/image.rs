//! One image prepared for a reader: greyscale, fitted to the screen (never
//! upscaled), grey levels reduced with dithering, re-encoded.

use std::io::Cursor;

use image::{
    DynamicImage, ImageFormat as Codec, ImageReader, Luma,
    codecs::{
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType as PngFilter, PngEncoder},
    },
    imageops::{ColorMap, FilterType, dither},
};

use crate::{Error, ImageFormat, Result};

/// How images are transformed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ImageSettings {
    /// Largest size (width, height), in pixels.
    pub max: (u32, u32),
    /// Turn to greyscale.
    pub grey: bool,
    /// JPEG quality, 1–100.
    pub quality: u8,
    /// Grey levels for PNG output (0 or ≥ 256: no reduction).
    pub levels: u8,
}

/// A transformed image.
#[derive(Debug)]
pub(crate) struct Processed {
    pub data: Vec<u8>,
    /// It was shrunk (so it must replace the original even if larger).
    pub resized: bool,
}

/// The image format of encoded bytes, if it is one we re-encode.
pub(crate) fn sniff(data: &[u8]) -> Option<ImageFormat> {
    match image::guess_format(data).ok()? {
        Codec::Jpeg => Some(ImageFormat::Jpeg),
        Codec::Png => Some(ImageFormat::Png),
        _ => None,
    }
}

/// Decodes `data` and re-encodes it as `format` with `settings`.
pub(crate) fn process(
    data: &[u8],
    format: ImageFormat,
    settings: ImageSettings,
) -> Result<Processed> {
    let mut image = ImageReader::new(Cursor::new(data))
        .with_guessed_format()?
        .decode()
        .map_err(image_error)?;
    let (max_width, max_height) = settings.max;
    let resized = image.width() > max_width || image.height() > max_height;
    if resized {
        image = image.resize(max_width, max_height, FilterType::Lanczos3);
    }
    if settings.grey {
        image = DynamicImage::ImageLuma8(image.to_luma8());
    }
    let mut output = Vec::new();
    match format {
        ImageFormat::Jpeg => {
            let encoder =
                JpegEncoder::new_with_quality(&mut output, settings.quality.clamp(1, 100));
            match image {
                DynamicImage::ImageLuma8(grey) => grey.write_with_encoder(encoder),
                other => other.to_rgb8().write_with_encoder(encoder),
            }
            .map_err(image_error)?;
        }
        ImageFormat::Png => {
            let encoder = PngEncoder::new_with_quality(
                &mut output,
                CompressionType::Best,
                PngFilter::Adaptive,
            );
            match image {
                DynamicImage::ImageLuma8(mut grey) => {
                    if (2..=255).contains(&settings.levels) {
                        dither(&mut grey, &GreyLevels(settings.levels));
                    }
                    grey.write_with_encoder(encoder)
                }
                other if other.color().has_alpha() => other.to_rgba8().write_with_encoder(encoder),
                other => other.to_rgb8().write_with_encoder(encoder),
            }
            .map_err(image_error)?;
        }
    }
    Ok(Processed {
        data: output,
        resized,
    })
}

fn image_error(error: image::ImageError) -> Error {
    Error::Image(error.to_string())
}

/// `levels` evenly spaced greys, black and white included.
struct GreyLevels(u8);

impl GreyLevels {
    fn step(&self) -> f32 {
        255.0 / f32::from(self.0.max(2) - 1)
    }
}

impl ColorMap for GreyLevels {
    type Color = Luma<u8>;

    fn index_of(&self, color: &Luma<u8>) -> usize {
        // Bounded by `levels - 1` (< 256), so the cast cannot truncate.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let index = (f32::from(color.0[0]) / self.step()).round() as usize;
        index
    }

    fn lookup(&self, index: usize) -> Option<Luma<u8>> {
        // At most 255 by construction of `index_of`.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        let value = (index as f32 * self.step()).round().min(255.0) as u8;
        Some(Luma([value]))
    }

    fn has_lookup(&self) -> bool {
        true
    }

    fn map_color(&self, color: &mut Luma<u8>) {
        if let Some(mapped) = self.lookup(self.index_of(color)) {
            *color = mapped;
        }
    }
}

/// A greyscale test pattern, handy for estimates of empty archives.
#[cfg(test)]
pub(crate) fn gradient(width: u32, height: u32) -> image::GrayImage {
    image::GrayImage::from_fn(width, height, |column, _| {
        Luma([u8::try_from(column * 255 / width.max(1)).unwrap_or(255)])
    })
}

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage};

    use super::*;

    const SETTINGS: ImageSettings = ImageSettings {
        max: (100, 100),
        grey: true,
        quality: 80,
        levels: 16,
    };

    fn encode(image: &DynamicImage, codec: Codec) -> Vec<u8> {
        let mut data = Vec::new();
        image.write_to(&mut Cursor::new(&mut data), codec).unwrap();
        data
    }

    #[test]
    fn test_large_colour_image_is_shrunk_and_greyed() {
        let colour = DynamicImage::ImageRgb8(RgbImage::from_pixel(400, 200, Rgb([200, 30, 30])));
        let processed = process(&encode(&colour, Codec::Png), ImageFormat::Jpeg, SETTINGS).unwrap();
        assert!(processed.resized);
        assert_eq!(sniff(&processed.data), Some(ImageFormat::Jpeg));
        let decoded = image::load_from_memory(&processed.data).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (100, 50));
        assert_eq!(decoded.color(), image::ColorType::L8);
    }

    #[test]
    fn test_small_image_is_never_upscaled_and_png_is_quantised() {
        let image = DynamicImage::ImageLuma8(gradient(64, 8));
        let processed = process(&encode(&image, Codec::Png), ImageFormat::Png, SETTINGS).unwrap();
        assert!(!processed.resized);
        let decoded = image::load_from_memory(&processed.data).unwrap().to_luma8();
        assert_eq!(decoded.dimensions(), (64, 8));
        let mut levels: Vec<u8> = decoded.pixels().map(|pixel| pixel.0[0]).collect();
        levels.sort_unstable();
        levels.dedup();
        assert!(levels.len() <= 16, "{levels:?}");
        assert!(
            levels.iter().all(|level| level % 17 == 0),
            "multiples of 255/15"
        );
    }

    #[test]
    fn test_colour_png_keeps_colour_and_alpha() {
        let settings = ImageSettings {
            grey: false,
            ..SETTINGS
        };
        let rgba = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            10,
            10,
            image::Rgba([1, 2, 3, 4]),
        ));
        let processed = process(&encode(&rgba, Codec::Png), ImageFormat::Png, settings).unwrap();
        let decoded = image::load_from_memory(&processed.data).unwrap();
        assert_eq!(decoded.color(), image::ColorType::Rgba8);
        let rgb = DynamicImage::ImageRgb8(RgbImage::from_pixel(10, 10, Rgb([9, 9, 9])));
        let processed = process(&encode(&rgb, Codec::Png), ImageFormat::Jpeg, settings).unwrap();
        assert_eq!(
            image::load_from_memory(&processed.data).unwrap().color(),
            image::ColorType::Rgb8
        );
    }

    #[test]
    fn test_garbage_is_an_image_error_and_sniffing() {
        assert!(matches!(
            process(b"nope", ImageFormat::Jpeg, SETTINGS),
            Err(Error::Image(_))
        ));
        assert_eq!(sniff(b"GIF89a"), None);
        assert_eq!(sniff(b"nope"), None);
        let levels = GreyLevels(16);
        assert_eq!(levels.index_of(&Luma([255])), 15);
        assert_eq!(levels.lookup(15), Some(Luma([255])));
        assert!(levels.has_lookup());
    }
}
