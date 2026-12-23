//! Preparing a book for a reader: which format it is sent as, image
//! transformations, and the size estimate shown before sending.

mod choice;
mod comic;
mod epub;
mod image;

use std::{
    fs,
    io::{Seek, Write},
    path::Path,
};

pub use self::choice::{BookImage, ImageChoice};
pub(crate) use self::{
    epub::{book_images, read_image},
    image::ImageSettings,
};
use crate::{
    BookFormat, DeviceProfile, Error, Limits, Result,
    archive::Archive,
    device::optimise::image::{Processed, process, sniff},
};

/// Images sampled to estimate the optimised size.
const ESTIMATE_SAMPLES: usize = 6;

/// Per-send choices.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SendOptions {
    /// Resize, grey and re-encode images for the device.
    pub optimise: bool,
    /// Images sent (EPUB only; comic pages are always sent).
    pub images: ImageChoice,
    /// Send again even if the device already has this version.
    pub force: bool,
}

impl Default for SendOptions {
    fn default() -> Self {
        Self {
            optimise: true,
            images: ImageChoice::All,
            force: false,
        }
    }
}

/// Size of a book before and after preparation, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SizeEstimate {
    /// Size of the library file.
    pub original: u64,
    /// Expected size on the device (sampled, so approximate).
    pub estimated: u64,
}

/// How a book is written for a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Preparation {
    /// Format on the device.
    pub output: BookFormat,
    /// Image transformation, if any.
    pub images: Option<ImageSettings>,
    /// Images kept (always [`ImageChoice::All`] for comics).
    pub keep: ImageChoice,
    /// Format of re-encoded comic pages.
    pub page_format: crate::ImageFormat,
}

impl Preparation {
    /// The preparation for sending a `format` book to `profile`.
    pub(crate) fn new(
        format: BookFormat,
        profile: &DeviceProfile,
        options: &SendOptions,
    ) -> Result<Self> {
        let output = if profile.supports(format) {
            format
        } else if format != BookFormat::Epub && profile.supports(BookFormat::Cbz) {
            BookFormat::Cbz
        } else {
            return Err(Error::UnsupportedOnDevice {
                device: profile.name.clone(),
                format: format.extension(),
            });
        };
        let images = options.optimise.then_some(ImageSettings {
            max: (profile.width, profile.height),
            grey: !profile.colour,
            quality: profile.jpeg_quality,
            levels: profile.grey_levels,
        });
        Ok(Self {
            output,
            images,
            keep: if format == BookFormat::Epub {
                options.images.clone()
            } else {
                ImageChoice::All
            },
            page_format: profile.image_format,
        })
    }

    /// Whether the file can be copied as is.
    pub(crate) fn is_plain_copy(&self, format: BookFormat) -> bool {
        self.output == format && self.images.is_none() && self.keep == ImageChoice::All
    }
}

/// Writes the prepared book (EPUB or CBZ) to `output` and returns it.
/// `progress` gets `(entries done, entries total)`.
pub(crate) fn write_prepared<W: Write + Seek>(
    source: &Path,
    format: BookFormat,
    preparation: &Preparation,
    limits: Limits,
    output: W,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<W> {
    match format {
        BookFormat::Epub => epub::rewrite(source, preparation, limits, output, progress),
        BookFormat::Cbz | BookFormat::Cbr | BookFormat::Cb7 => {
            comic::rewrite(source, format, preparation, limits, output, progress)
        }
    }
}

/// Estimated size of the book on the device: images are sampled and the
/// ratio applied to all of them (they dominate the size of illustrated
/// books and comics; text barely changes).
///
/// # Errors
///
/// [`Error::UnsupportedOnDevice`], archive or I/O errors.
pub fn estimate(
    source: &Path,
    profile: &DeviceProfile,
    options: &SendOptions,
    limits: Limits,
) -> Result<SizeEstimate> {
    let original = fs::metadata(source)?.len();
    let format = BookFormat::detect(source)?;
    let preparation = Preparation::new(format, profile, options)?;
    if preparation.is_plain_copy(format) {
        return Ok(SizeEstimate {
            original,
            estimated: original,
        });
    }
    let mut archive = Archive::open(source, format, limits)?;
    let removed = if preparation.keep == ImageChoice::All {
        Default::default()
    } else {
        epub::removed_images(source, &preparation.keep, limits)?
    };
    let images: Vec<(String, u64)> = archive
        .entries()
        .iter()
        .filter(|entry| crate::comic::image_media_type(&entry.name).is_some())
        .map(|entry| (entry.name.clone(), entry.size))
        .collect();
    let image_bytes: u64 = images.iter().map(|(_, size)| size).sum();
    let removed_bytes: u64 = images
        .iter()
        .filter(|(name, _)| removed.contains(name))
        .map(|(_, size)| size)
        .sum();
    let kept: Vec<&(String, u64)> = images
        .iter()
        .filter(|(name, _)| !removed.contains(name))
        .collect();
    let ratio = match preparation.images {
        Some(settings) if !kept.is_empty() => {
            let step = (kept.len() / ESTIMATE_SAMPLES).max(1);
            let (mut before, mut after) = (0u64, 0u64);
            for (name, size) in kept.iter().step_by(step).take(ESTIMATE_SAMPLES) {
                let data = archive.read_entry(name)?;
                let target = match format {
                    BookFormat::Epub => sniff(&data),
                    _ => Some(preparation.page_format),
                };
                let result = target.and_then(|target| process(&data, target, settings).ok());
                before += size;
                after += choose(&data, result.as_ref()).len() as u64;
            }
            #[allow(clippy::cast_precision_loss)] // ratio of byte counts
            let ratio = after as f64 / before.max(1) as f64;
            ratio
        }
        _ => 1.0,
    };
    let kept_bytes = image_bytes - removed_bytes;
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let kept_after = (kept_bytes as f64 * ratio) as u64;
    Ok(SizeEstimate {
        original,
        estimated: original.saturating_sub(image_bytes) + kept_after,
    })
}

/// Whether a processed image replaces an original of `original_len` bytes:
/// always when shrunk to fit the screen, otherwise only if smaller.
fn prefer(original_len: usize, processed: &Processed) -> bool {
    processed.resized || processed.data.len() < original_len
}

/// The processed image if it replaces the original, else the original.
fn choose<'data>(original: &'data [u8], processed: Option<&'data Processed>) -> &'data [u8] {
    match processed {
        Some(processed) if prefer(original.len(), processed) => &processed.data,
        _ => original,
    }
}
