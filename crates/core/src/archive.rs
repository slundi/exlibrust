//! Uniform, limit-enforcing read access to zip, 7z and RAR archives.
//!
//! Entry names are only ever used as lookup keys inside the archive, never
//! as filesystem paths, so path traversal (`../../etc/passwd`) is harmless.

use std::{
    fs::File,
    io::{BufReader, Read},
    path::{Path, PathBuf},
};

use crate::{BookFormat, Error, Limits, Result};

/// A regular file inside an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// Name with separators normalised to `/`.
    pub name: String,
    /// Declared uncompressed size, in bytes.
    pub size: u64,
    /// Name exactly as stored, used to look the entry up in the backend.
    raw_name: String,
}

impl Entry {
    pub(crate) fn new(raw_name: &str, size: u64) -> Self {
        Self {
            name: raw_name.replace('\\', "/"),
            size,
            raw_name: raw_name.to_owned(),
        }
    }
}

/// An open archive.
pub(crate) struct Archive {
    path: PathBuf,
    limits: Limits,
    entries: Vec<Entry>,
    backend: Backend,
}

enum Backend {
    Zip(Box<zip::ZipArchive<BufReader<File>>>),
    SevenZip(Box<sevenz_rust2::ArchiveReader<File>>),
    #[cfg(feature = "cbr")]
    Rar,
}

impl Archive {
    /// Opens `path` as the container behind `format` (EPUB and CBZ are zips)
    /// and lists its file entries.
    pub fn open(path: &Path, format: BookFormat, limits: Limits) -> Result<Self> {
        let (backend, entries) = match format {
            BookFormat::Epub | BookFormat::Cbz => open_zip(path, limits)?,
            BookFormat::Cb7 => open_seven_zip(path, limits)?,
            BookFormat::Cbr => open_rar(path, limits)?,
        };
        Ok(Self {
            path: path.to_path_buf(),
            limits,
            entries,
            backend,
        })
    }

    /// File entries, in archive order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Reads an entry (by normalised name), refusing more than `max` bytes.
    pub fn read(&mut self, name: &str, max: u64) -> Result<Vec<u8>> {
        let entry = self
            .entries
            .iter()
            .find(|entry| entry.name == name)
            .ok_or_else(|| Error::malformed(&self.path, format!("no entry named {name:?}")))?;
        self.check_size(entry.size, max)?;
        let raw_name = entry.raw_name.clone();
        let data = match &mut self.backend {
            Backend::Zip(archive) => {
                let file = archive
                    .by_name(&raw_name)
                    .map_err(|error| Error::malformed(&self.path, error))?;
                // Bound the decompressed output too: the declared size may lie.
                let mut data = Vec::new();
                file.take(max.saturating_add(1)).read_to_end(&mut data)?;
                data
            }
            Backend::SevenZip(reader) => reader
                .read_file(&raw_name)
                .map_err(|error| Error::malformed(&self.path, error))?,
            #[cfg(feature = "cbr")]
            Backend::Rar => read_rar(&self.path, &raw_name)?,
        };
        self.check_size(data.len() as u64, max)?;
        Ok(data)
    }

    /// Reads an entry with the per-entry size limit.
    pub fn read_entry(&mut self, name: &str) -> Result<Vec<u8>> {
        self.read(name, self.limits.max_entry_size)
    }

    fn check_size(&self, actual: u64, max: u64) -> Result<()> {
        if actual > max {
            return Err(Error::LimitExceeded {
                path: self.path.clone(),
                what: "entry size",
                actual,
                max,
            });
        }
        Ok(())
    }
}

fn check_entry_count(path: &Path, count: u64, limits: Limits) -> Result<()> {
    if count > limits.max_entries {
        return Err(Error::LimitExceeded {
            path: path.to_path_buf(),
            what: "entry count",
            actual: count,
            max: limits.max_entries,
        });
    }
    Ok(())
}

fn open_zip(path: &Path, limits: Limits) -> Result<(Backend, Vec<Entry>)> {
    let mut archive = zip::ZipArchive::new(BufReader::new(File::open(path)?))
        .map_err(|error| Error::malformed(path, error))?;
    check_entry_count(path, archive.len() as u64, limits)?;
    let mut entries = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        // Raw access: no decompression (and no password needed) to list.
        let file = archive
            .by_index_raw(index)
            .map_err(|error| Error::malformed(path, error))?;
        if file.is_file() {
            let name = file.name().map_err(|error| Error::malformed(path, error))?;
            entries.push(Entry::new(&name, file.size()));
        }
    }
    Ok((Backend::Zip(Box::new(archive)), entries))
}

fn open_seven_zip(path: &Path, limits: Limits) -> Result<(Backend, Vec<Entry>)> {
    let reader =
        sevenz_rust2::ArchiveReader::new(File::open(path)?, sevenz_rust2::Password::empty())
            .map_err(|error| Error::malformed(path, error))?;
    let files = &reader.archive().files;
    check_entry_count(path, files.len() as u64, limits)?;
    let entries = files
        .iter()
        .filter(|file| !file.is_directory && !file.is_anti_item)
        .map(|file| Entry::new(&file.name, file.size))
        .collect();
    Ok((Backend::SevenZip(Box::new(reader)), entries))
}

#[cfg(feature = "cbr")]
fn open_rar(path: &Path, limits: Limits) -> Result<(Backend, Vec<Entry>)> {
    // UnRAR needs the file to exist; surface a proper I/O error otherwise.
    File::open(path)?;
    let mut cursor = unrar::Archive::new(path)
        .open_for_listing()
        .map_err(|error| Error::malformed(path, error))?;
    let mut entries = Vec::new();
    let mut count = 0_u64;
    while let Some(header) = cursor
        .read_header()
        .map_err(|error| Error::malformed(path, error))?
    {
        count += 1;
        check_entry_count(path, count, limits)?;
        let entry = header.entry();
        if entry.is_file() {
            entries.push(Entry::new(
                &entry.filename.to_string_lossy(),
                entry.unpacked_size,
            ));
        }
        cursor = header
            .skip()
            .map_err(|error| Error::malformed(path, error))?;
    }
    Ok((Backend::Rar, entries))
}

#[cfg(not(feature = "cbr"))]
fn open_rar(path: &Path, _limits: Limits) -> Result<(Backend, Vec<Entry>)> {
    Err(Error::FeatureDisabled {
        path: path.to_path_buf(),
        feature: "cbr",
    })
}

/// UnRAR only reads sequentially: walk the headers up to the wanted entry.
/// The declared size was checked by the caller and UnRAR stops at it.
#[cfg(feature = "cbr")]
fn read_rar(path: &Path, raw_name: &str) -> Result<Vec<u8>> {
    let mut cursor = unrar::Archive::new(path)
        .open_for_processing()
        .map_err(|error| Error::malformed(path, error))?;
    while let Some(header) = cursor
        .read_header()
        .map_err(|error| Error::malformed(path, error))?
    {
        if header.entry().filename.to_string_lossy() == raw_name {
            let (data, _rest) = header
                .read()
                .map_err(|error| Error::malformed(path, error))?;
            return Ok(data);
        }
        cursor = header
            .skip()
            .map_err(|error| Error::malformed(path, error))?;
    }
    Err(Error::malformed(
        path,
        format!("no entry named {raw_name:?}"),
    ))
}

impl std::fmt::Debug for Archive {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Archive")
            .field("path", &self.path)
            .field("entries", &self.entries.len())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_entry_new_normalises_backslashes() {
        let entry = Entry::new(r"chapter 1\page 01.jpg", 3);
        assert_eq!(entry.name, "chapter 1/page 01.jpg");
        assert_eq!(entry.raw_name, r"chapter 1\page 01.jpg");
    }

    #[test]
    fn test_check_entry_count_rejects_above_limit() {
        let limits = Limits {
            max_entries: 2,
            ..Limits::DEFAULT
        };
        assert!(check_entry_count(Path::new("a.cbz"), 2, limits).is_ok());
        let error = check_entry_count(Path::new("a.cbz"), 3, limits).unwrap_err();
        assert!(matches!(
            error,
            Error::LimitExceeded {
                what: "entry count",
                actual: 3,
                max: 2,
                ..
            }
        ));
    }

    #[test]
    fn test_open_missing_file_is_io_error() {
        for format in BookFormat::ALL {
            let result = Archive::open(Path::new("/nonexistent/book"), format, Limits::DEFAULT);
            assert!(
                matches!(result, Err(Error::Io(_) | Error::FeatureDisabled { .. })),
                "{format}"
            );
        }
    }
}
