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
pub enum SendStage {
    /// Rebuilding the book (`done` / `total` are entries).
    Preparing,
    /// Copying to the device (`done` / `total` are bytes).
    Copying,
}

/// Progress of a send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

/// Copies `source` to `destination` through `destination.part` (renamed at
/// the end, so a reader never sees half a book), reporting bytes copied.
///
/// # Errors
///
/// [`Error::DeviceFull`] when the device runs out of space, other I/O errors.
pub(crate) fn copy_to_device(
    source: &Path,
    destination: &Path,
    device_label: &str,
    progress: &dyn Fn(SendProgress),
) -> Result<u64> {
    let total = fs::metadata(source)?.len();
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
    fn test_temp_file_is_removed_on_drop() {
        let path = std::env::temp_dir().join(format!("exlibrust-temp-{}", std::process::id()));
        fs::write(&path, b"x").unwrap();
        drop(TempFile(path.clone()));
        assert!(!path.exists());
        drop(TempFile(path));
    }
}
