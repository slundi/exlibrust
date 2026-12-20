//! Sending books to e-readers and remembering what each device holds, so
//! unchanged books are skipped and copies can be removed later.

use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::{OptionalExtension, params};

use super::{BookFile, BookId, Library, layout::sanitise, now, path_str};
use crate::{
    BookFormat, Error, Limits, Result,
    device::{
        Device, SendOptions, SendProgress, SendStage, SizeEstimate, TempFile, copy_to_device,
        optimise::{Preparation, write_prepared},
    },
};

/// A book copied to a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCopy {
    /// Book in the library.
    pub book_id: BookId,
    /// Its title, for listings.
    pub title: Option<String>,
    /// Location relative to the device root.
    pub path: PathBuf,
    /// Size on the device, in bytes.
    pub size: u64,
    /// When it was sent (seconds since the Unix epoch).
    pub sent_at: i64,
}

/// What [`Library::send_to_device`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendOutcome {
    /// The book was prepared and copied.
    Sent {
        /// Absolute path on the device.
        path: PathBuf,
        /// Size written, in bytes.
        size: u64,
    },
    /// The device already holds this version with the same settings.
    Unchanged {
        /// Absolute path on the device.
        path: PathBuf,
    },
}

/// The file to send and how.
struct Plan {
    file: BookFile,
    preparation: Preparation,
    /// Destination relative to the device root.
    relative: PathBuf,
    settings: String,
}

impl Library {
    /// Prepares a book for `device` (format, images) and copies it there,
    /// unless the device already has this version with the same settings
    /// (`options.force` sends anyway).
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], [`Error::UnsupportedOnDevice`],
    /// [`Error::DeviceFull`], archive, image, I/O or database errors. The
    /// device never keeps a partial file.
    pub fn send_to_device(
        &self,
        id: BookId,
        device: &Device,
        options: SendOptions,
        limits: Limits,
        progress: &(dyn Fn(SendProgress) + Sync),
    ) -> Result<SendOutcome> {
        let plan = self.plan(id, device, options)?;
        let destination = device.root.join(&plan.relative);
        let previous = self.device_copy(&device.key, id)?;
        if let Some(copy) = &previous
            && !options.force
            && self.unchanged(device, id, &plan)?
        {
            log::info!("{} already on {}", copy.path.display(), device.label);
            return Ok(SendOutcome::Unchanged { path: destination });
        }

        let size = if plan.preparation.is_plain_copy(plan.file.format) {
            copy_to_device(&plan.file.path, &destination, &device.label, progress)?
        } else {
            let temporary = TempFile(temporary_path(id, plan.preparation.output));
            let output = BufWriter::new(File::create(&temporary.0)?);
            let report = |done, total| {
                progress(SendProgress {
                    stage: SendStage::Preparing,
                    done,
                    total,
                });
            };
            let mut writer = write_prepared(
                &plan.file.path,
                plan.file.format,
                &plan.preparation,
                limits,
                output,
                &report,
            )?;
            writer.flush()?;
            drop(writer);
            copy_to_device(&temporary.0, &destination, &device.label, progress)?
        };

        // A renamed book leaves its old copy behind otherwise.
        if let Some(copy) = previous
            && copy.path != plan.relative
        {
            remove_file_if_exists(&device.root.join(&copy.path))?;
        }
        self.connection.execute(
            "INSERT INTO device_copies (device, book_id, path, source_hash, settings, size, sent_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (device, book_id) DO UPDATE SET
                path = excluded.path, source_hash = excluded.source_hash,
                settings = excluded.settings, size = excluded.size, sent_at = excluded.sent_at",
            params![
                device.key,
                id.0,
                path_str(&plan.relative)?,
                plan.file.hash,
                plan.settings,
                i64::try_from(size).unwrap_or(i64::MAX),
                now()
            ],
        )?;
        log::info!("sent book {id} to {} ({size} bytes)", destination.display());
        Ok(SendOutcome::Sent {
            path: destination,
            size,
        })
    }

    /// Size of the book before and after preparation for `device`.
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], [`Error::UnsupportedOnDevice`], archive or
    /// I/O errors.
    pub fn estimate_send(
        &self,
        id: BookId,
        device: &Device,
        options: SendOptions,
        limits: Limits,
    ) -> Result<SizeEstimate> {
        let plan = self.plan(id, device, options)?;
        crate::device::estimate(&plan.file.path, &device.profile, options, limits)
    }

    /// Whether `device` holds the current version of a book, sent with the
    /// same settings.
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], [`Error::UnsupportedOnDevice`], database
    /// errors.
    pub fn is_on_device(&self, id: BookId, device: &Device, options: SendOptions) -> Result<bool> {
        let plan = self.plan(id, device, options)?;
        self.unchanged(device, id, &plan)
    }

    /// Books sent to the device with this key, by title.
    ///
    /// # Errors
    ///
    /// Database errors.
    pub fn device_copies(&self, device_key: &str) -> Result<Vec<DeviceCopy>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT c.book_id, b.title, c.path, c.size, c.sent_at
             FROM device_copies c JOIN books b ON b.id = c.book_id
             WHERE c.device = ?1 ORDER BY b.title COLLATE NATSORT, c.book_id",
        )?;
        let copies = statement
            .query_map([device_key], read_copy)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(copies)
    }

    /// The copy of a book on a device, if any.
    ///
    /// # Errors
    ///
    /// Database errors.
    pub fn device_copy(&self, device_key: &str, id: BookId) -> Result<Option<DeviceCopy>> {
        Ok(self
            .connection
            .query_row(
                "SELECT c.book_id, b.title, c.path, c.size, c.sent_at
                 FROM device_copies c JOIN books b ON b.id = c.book_id
                 WHERE c.device = ?1 AND c.book_id = ?2",
                params![device_key, id.0],
                read_copy,
            )
            .optional()?)
    }

    /// Deletes a book from the device and forgets the copy. Returns whether
    /// a copy was known.
    ///
    /// # Errors
    ///
    /// I/O or database errors.
    pub fn remove_from_device(&self, id: BookId, device: &Device) -> Result<bool> {
        let Some(copy) = self.device_copy(&device.key, id)? else {
            return Ok(false);
        };
        let path = device.root.join(&copy.path);
        remove_file_if_exists(&path)?;
        if let Some(folder) = path.parent()
            && folder != device.books_folder()
            && fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_none())
        {
            fs::remove_dir(folder)?;
        }
        self.connection.execute(
            "DELETE FROM device_copies WHERE device = ?1 AND book_id = ?2",
            params![device.key, id.0],
        )?;
        log::info!("removed {} from {}", copy.path.display(), device.label);
        Ok(true)
    }

    fn plan(&self, id: BookId, device: &Device, options: SendOptions) -> Result<Plan> {
        let book = self.book(id)?;
        let available: Vec<&BookFile> = book
            .files
            .iter()
            .filter(|file| !file.missing && file.path.is_file())
            .collect();
        // Prefer a file the device opens as is.
        let file = available
            .iter()
            .find(|file| device.profile.supports(file.format))
            .or_else(|| available.first())
            .ok_or_else(|| {
                Error::Io(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "the file of this book is missing",
                ))
            })?;
        let preparation = Preparation::new(file.format, &device.profile, options)?;
        let author = sanitise(
            book.metadata
                .authors
                .first()
                .map_or("Unknown", String::as_str),
            "Unknown",
        );
        let stem = file
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned());
        let title = sanitise(
            book.metadata
                .title
                .as_deref()
                .or(stem.as_deref())
                .unwrap_or("Untitled"),
            "Untitled",
        );
        let folder = Path::new(&device.profile.folder);
        let relative = folder
            .join(author)
            .join(format!("{title}.{}", preparation.output.extension()));
        let fingerprint = format!(
            "{:?}|{:?}|{}",
            device.profile, preparation, options.remove_images
        );
        Ok(Plan {
            file: (*file).clone(),
            preparation,
            relative,
            settings: format!(
                "{:032x}",
                twox_hash::XxHash3_128::oneshot(fingerprint.as_bytes())
            ),
        })
    }

    fn unchanged(&self, device: &Device, id: BookId, plan: &Plan) -> Result<bool> {
        let row: Option<(String, String, String, i64)> = self
            .connection
            .query_row(
                "SELECT path, source_hash, settings, size FROM device_copies
                 WHERE device = ?1 AND book_id = ?2",
                params![device.key, id.0],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        Ok(row.is_some_and(|(path, hash, settings, size)| {
            let on_device = device.root.join(&path);
            hash == plan.file.hash
                && settings == plan.settings
                && Path::new(&path) == plan.relative
                && fs::metadata(&on_device).is_ok_and(|metadata| {
                    i64::try_from(metadata.len()).is_ok_and(|len| len == size)
                })
        }))
    }
}

fn read_copy(row: &rusqlite::Row<'_>) -> rusqlite::Result<DeviceCopy> {
    Ok(DeviceCopy {
        book_id: BookId(row.get(0)?),
        title: row.get(1)?,
        path: PathBuf::from(row.get::<_, String>(2)?),
        size: u64::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
        sent_at: row.get(4)?,
    })
}

/// A unique path in the system temporary folder for a prepared book.
fn temporary_path(id: BookId, format: BookFormat) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos());
    std::env::temp_dir().join(format!(
        "exlibrust-send-{}-{id}-{nanos}.{}",
        std::process::id(),
        format.extension()
    ))
}

fn remove_file_if_exists(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}
