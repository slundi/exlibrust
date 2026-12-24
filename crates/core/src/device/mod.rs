//! E-readers: profiles, detection of mounted readers, book preparation
//! (format, images) and copying.
//!
//! Sending is driven by [`Library::send_to_device`](crate::Library::send_to_device),
//! which also remembers what each device holds.

mod detect;
pub(crate) mod optimise;
mod profile;

use std::{
    fs::{self, File},
    io::{self, BufWriter, Read, Write},
    path::{Path, PathBuf},
};

pub(crate) use self::profile::parse_devices;
pub use self::{
    detect::{Device, detect, detect_in, effective_profiles, mount_points},
    optimise::{BookImage, ImageChoice, SendOptions, SizeEstimate, estimate},
    profile::{DeviceProfile, ImageFormat, PRESETS},
};
use crate::{Error, Result};

/// Bytes copied between progress reports.
const CHUNK: usize = 1 << 20;

/// Stage of a send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum SendStage {
    /// Rebuilding the book (`done` / `total` are entries).
    Preparing,
    /// Copying to the device (`done` / `total` are bytes).
    Copying,
}

/// Progress of a send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SendProgress {
    /// Current stage.
    pub stage: SendStage,
    /// Work done.
    pub done: u64,
    /// Work to do.
    pub total: u64,
}

/// Removes a file when dropped (temporary files on every exit path).
pub(crate) struct TempFile(pub PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        if self.0.exists()
            && let Err(error) = fs::remove_file(&self.0)
        {
            log::warn!("cannot remove {}: {error}", self.0.display());
        }
    }
}

/// Room kept free on a reader beyond the book itself: file system blocks
/// rounded up, and the reader's own database, written on the same storage.
pub const SPACE_MARGIN: u64 = 1 << 20;

/// Bytes available to the user on the file system holding `path` (or its
/// nearest existing parent folder); `None` when the system cannot tell.
#[must_use]
pub fn free_space(path: &Path) -> Option<u64> {
    let existing = path.ancestors().find(|folder| folder.exists())?;
    fs4::available_space(existing)
        .inspect_err(|error| {
            log::debug!("free space of {} unknown: {error}", existing.display());
        })
        .ok()
}

/// Whether `needed` bytes fit in `free` bytes with [`SPACE_MARGIN`] to
/// spare, as a send checks it; an unknown free space fits (the copy tries).
///
/// # Examples
///
/// ```
/// use exlibrust_core::device::{SPACE_MARGIN, fits};
///
/// assert!(fits(10, Some(SPACE_MARGIN + 10)));
/// assert!(!fits(11, Some(SPACE_MARGIN + 10)));
/// assert!(fits(u64::MAX, None));
/// ```
#[must_use]
pub fn fits(needed: u64, free: Option<u64>) -> bool {
    free.is_none_or(|free| needed <= free.saturating_sub(SPACE_MARGIN))
}

/// Refuses a copy of `needed` bytes that does not [`fit`](fits) in `free`
/// bytes.
fn check_space(needed: u64, free: Option<u64>, device_label: &str) -> Result<()> {
    match free {
        Some(free) if !fits(needed, Some(free)) => {
            log::warn!("{device_label}: {needed} bytes needed, {free} free");
            Err(Error::DeviceFull {
                device: device_label.to_owned(),
                needed,
            })
        }
        _ => Ok(()),
    }
}

/// Copies `source` to `destination` through `destination.part` (renamed at
/// the end, so a reader never sees half a book), reporting bytes copied.
/// Nothing is written when the device has not room enough ([`free_space`]):
/// the old copy of the book, if any, stays until the new one is complete,
/// so the whole size is needed.
///
/// # Errors
///
/// [`Error::DeviceFull`] when the book does not fit, or the device runs out
/// of space while copying; other I/O errors.
pub(crate) fn copy_to_device(
    source: &Path,
    destination: &Path,
    device_label: &str,
    progress: &dyn Fn(SendProgress),
) -> Result<u64> {
    let total = fs::metadata(source)?.len();
    check_space(total, free_space(destination), device_label)?;
    if let Some(folder) = destination.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut partial_name = destination.as_os_str().to_owned();
    partial_name.push(".part");
    let partial = TempFile(PathBuf::from(partial_name));
    let full = |error: io::Error| match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Error::DeviceFull {
            device: device_label.to_owned(),
            needed: total,
        },
        _ => Error::Io(error),
    };
    {
        let mut input = File::open(source)?;
        let mut output = BufWriter::new(File::create(&partial.0).map_err(full)?);
        let mut buffer = vec![0; CHUNK];
        let mut done = 0;
        progress(SendProgress {
            stage: SendStage::Copying,
            done,
            total,
        });
        loop {
            let read = input.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            output.write_all(&buffer[..read]).map_err(full)?;
            done += read as u64;
            progress(SendProgress {
                stage: SendStage::Copying,
                done,
                total,
            });
        }
        let file = output
            .into_inner()
            .map_err(|error| full(error.into_error()))?;
        // Readers are unplugged right after: make sure the data is there.
        file.sync_all().map_err(full)?;
    }
    if destination.exists() {
        fs::remove_file(destination)?;
    }
    fs::rename(&partial.0, destination)?;
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_copy_writes_through_a_part_file_and_reports_bytes() {
        let folder = std::env::temp_dir().join(format!("exlibrust-copy-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let source = folder.join("book.epub");
        fs::write(&source, vec![7u8; CHUNK + 10]).unwrap();
        let destination = folder.join("device/Books/Author/book.epub");
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::write(&destination, b"old").unwrap();
        let reports = std::sync::Mutex::new(Vec::new());
        let size = copy_to_device(&source, &destination, "KOBO", &|progress| {
            reports.lock().unwrap().push(progress.done);
        })
        .unwrap();
        assert_eq!(size, CHUNK as u64 + 10);
        assert_eq!(fs::read(&destination).unwrap().len(), CHUNK + 10);
        assert_eq!(
            *reports.lock().unwrap(),
            [0, CHUNK as u64, CHUNK as u64 + 10]
        );
        assert!(!folder.join("device/Books/Author/book.epub.part").exists());
        assert!(copy_to_device(&folder.join("missing"), &destination, "KOBO", &|_| {}).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn test_check_space_keeps_a_margin_and_lets_unknown_space_try() {
        assert!(check_space(10, None, "KOBO").is_ok());
        assert!(check_space(10, Some(SPACE_MARGIN + 10), "KOBO").is_ok());
        let refused = check_space(10, Some(SPACE_MARGIN + 9), "KOBO");
        assert!(
            matches!(&refused, Err(Error::DeviceFull { device, needed: 10 }) if device == "KOBO"),
            "{refused:?}"
        );
        assert!(check_space(u64::MAX, Some(u64::MAX), "KOBO").is_err());
    }

    #[test]
    fn test_fits_keeps_the_margin_and_trusts_an_unknown_space() {
        assert!(fits(0, Some(SPACE_MARGIN)));
        assert!(!fits(1, Some(SPACE_MARGIN)));
        assert!(!fits(1, Some(0)));
        assert!(fits(u64::MAX, None));
    }

    #[test]
    fn test_free_space_looks_at_the_nearest_existing_folder() {
        let temp = std::env::temp_dir();
        let free = free_space(&temp).expect("the temporary folder's file system");
        assert!(free > 0);
        let missing = temp.join(format!("exlibrust-none-{}/a/b.epub", std::process::id()));
        assert!(free_space(&missing).is_some());
    }

    #[test]
    fn test_copy_refuses_a_book_larger_than_the_free_space() {
        let folder = std::env::temp_dir().join(format!("exlibrust-full-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let source = folder.join("huge.cbz");
        let free = free_space(&folder).unwrap();
        // Sparse: as large as wanted, without using the space.
        let sized = File::create(&source).and_then(|file| file.set_len(free + 2 * SPACE_MARGIN));
        if sized.is_err() {
            log::warn!("no sparse files here: test skipped");
            fs::remove_dir_all(&folder).unwrap();
            return;
        }
        let destination = folder.join("device/Books/huge.cbz");
        let copied = copy_to_device(&source, &destination, "KOBO", &|_| {
            panic!("nothing is copied");
        });
        assert!(
            matches!(copied, Err(Error::DeviceFull { needed, .. }) if needed == free + 2 * SPACE_MARGIN),
            "{copied:?}"
        );
        assert!(!folder.join("device").exists(), "nothing written");
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn test_temp_file_is_removed_on_drop() {
        let path = std::env::temp_dir().join(format!("exlibrust-temp-{}", std::process::id()));
        fs::write(&path, b"x").unwrap();
        drop(TempFile(path.clone()));
        assert!(!path.exists());
        drop(TempFile(path));
    }
}
