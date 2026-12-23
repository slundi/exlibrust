//! Importing files: scan, parallel extraction (hash, metadata, thumbnail),
//! then sequential saving with duplicate detection.

use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use rayon::prelude::*;
use rusqlite::{OptionalExtension, params};
use walkdir::WalkDir;

use super::{
    BookId, Library, LibraryMode, now, path_str, remove_empty_parents, rename,
    signature::{self, Signature},
    store::{kind_str, write_metadata},
    text, thumbnail,
};
use crate::{
    BookFormat, BookMetadata, BookRecord, Error, Limits, MediaKind, Result, open_with_limits,
};

/// Options of [`Library::import`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportOptions {
    /// Also skip books matching an existing one by ISBN or by title and first
    /// author. Identical files are always skipped.
    pub skip_duplicates: bool,
    /// Height of cover thumbnails, in pixels.
    pub thumbnail_height: u32,
    /// Limits applied when reading the files.
    pub limits: Limits,
    /// Index the files where they are, even in a [`LibraryMode::Managed`]
    /// library: nothing is copied and the files are never renamed, as in a
    /// [`LibraryMode::Referenced`] library.
    pub in_place: bool,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            skip_duplicates: true,
            thumbnail_height: 400,
            limits: Limits::DEFAULT,
            in_place: false,
        }
    }
}

/// Phase of an import, reported through [`ImportProgress`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum ImportStage {
    /// Walking folders; `total` is not known yet.
    Scanning,
    /// Hashing files and reading metadata and covers (in parallel).
    Reading,
    /// Writing to the catalogue (and copying in managed mode).
    Saving,
}

/// Progress callback payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ImportProgress {
    /// Current phase.
    pub stage: ImportStage,
    /// Items done in this phase.
    pub done: usize,
    /// Items in this phase.
    pub total: usize,
}

/// Why a file was not imported as a new book.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum DuplicateReason {
    /// Same content as a file already in the library.
    SameFile,
    /// Same ISBN as an existing book.
    SameIsbn,
    /// Same normalised title and first author as an existing book.
    SameTitleAndAuthor,
}

/// A skipped duplicate.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Duplicate {
    /// File that was not imported.
    pub path: PathBuf,
    /// Book it duplicates.
    pub existing: BookId,
    /// How it was matched.
    pub reason: DuplicateReason,
}

/// A file that could not be imported.
#[derive(Debug)]
pub struct ImportFailure {
    /// File (or folder) concerned.
    pub path: PathBuf,
    /// Cause.
    pub error: Error,
}

/// Outcome of [`Library::import`].
#[derive(Debug, Default)]
pub struct ImportReport {
    /// New books, in input order.
    pub added: Vec<BookId>,
    /// Skipped duplicates.
    pub duplicates: Vec<Duplicate>,
    /// Files that failed.
    pub failures: Vec<ImportFailure>,
}

/// Data read from a file before touching the catalogue.
struct Extracted {
    path: PathBuf,
    size: u64,
    hash: String,
    format: BookFormat,
    media_kind: MediaKind,
    metadata: BookMetadata,
    thumbnail: Option<Vec<u8>>,
    signature: Signature,
}

impl Library {
    /// Imports files and folders (scanned recursively for supported
    /// extensions; hidden entries skipped). Files given explicitly are tried
    /// whatever their extension.
    ///
    /// One failing file never aborts the import: it is listed in
    /// [`ImportReport::failures`]. `progress` is called from worker threads.
    ///
    /// # Errors
    ///
    /// Only for failures affecting the whole import (none today); per-file
    /// problems go to the report.
    pub fn import(
        &mut self,
        inputs: &[PathBuf],
        options: &ImportOptions,
        progress: &(dyn Fn(ImportProgress) + Sync),
    ) -> Result<ImportReport> {
        let mut report = ImportReport::default();
        progress(ImportProgress {
            stage: ImportStage::Scanning,
            done: 0,
            total: 0,
        });
        let files = walk_files(
            inputs,
            |path| BookFormat::from_path(path).is_ok(),
            &mut report.failures,
        );
        self.import_files(files, options, progress, &mut report);
        Ok(report)
    }

    /// Reads `files` in parallel then saves them in order, adding to
    /// `report`. Reports the [`ImportStage::Reading`] and
    /// [`ImportStage::Saving`] stages.
    pub(super) fn import_files(
        &mut self,
        files: Vec<PathBuf>,
        options: &ImportOptions,
        progress: &(dyn Fn(ImportProgress) + Sync),
        report: &mut ImportReport,
    ) {
        let total = files.len();
        let done = AtomicUsize::new(0);
        let extracted: Vec<(PathBuf, Result<Extracted>)> = files
            .into_par_iter()
            .map(|path| {
                let result = extract(&path, options);
                let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
                progress(ImportProgress {
                    stage: ImportStage::Reading,
                    done: finished,
                    total,
                });
                (path, result)
            })
            .collect();

        for (index, (path, result)) in extracted.into_iter().enumerate() {
            match result.and_then(|item| self.save(item, options)) {
                Ok(Saved::Added(id)) => report.added.push(id),
                Ok(Saved::Duplicate(existing, reason)) => {
                    log::info!("skipping {}: duplicate of book {existing}", path.display());
                    report.duplicates.push(Duplicate {
                        path,
                        existing,
                        reason,
                    });
                }
                Err(error) => {
                    log::warn!("cannot import {}: {error}", path.display());
                    report.failures.push(ImportFailure { path, error });
                }
            }
            progress(ImportProgress {
                stage: ImportStage::Saving,
                done: index + 1,
                total,
            });
        }
    }

    /// The book of the library matching `key` for `reason`, if any.
    pub(super) fn lookup(&self, reason: DuplicateReason, key: &str) -> Result<Option<BookId>> {
        let sql = match reason {
            DuplicateReason::SameFile => "SELECT book_id FROM files WHERE hash = ?1",
            DuplicateReason::SameIsbn => "SELECT id FROM books WHERE isbn = ?1",
            DuplicateReason::SameTitleAndAuthor => "SELECT id FROM books WHERE match_key = ?1",
        };
        Ok(self
            .connection
            .prepare_cached(sql)?
            .query_row([key], |row| row.get(0))
            .optional()?
            .map(BookId))
    }

    fn find_duplicate(
        &self,
        keys: &MatchKeys,
        options: &ImportOptions,
    ) -> Result<Option<(BookId, DuplicateReason)>> {
        for (reason, key) in keys.candidates(options.skip_duplicates) {
            if let Some(id) = self.lookup(reason, key)? {
                return Ok(Some((id, reason)));
            }
        }
        Ok(None)
    }

    fn save(&mut self, item: Extracted, options: &ImportOptions) -> Result<Saved> {
        let keys = MatchKeys::new(item.hash.clone(), &item.metadata);
        if let Some((existing, reason)) = self.find_duplicate(&keys, options)? {
            return Ok(Saved::Duplicate(existing, reason));
        }
        let source = path_str(&item.path)?.to_owned();
        let transaction = self.connection.transaction()?;
        let timestamp = now();
        transaction.execute(
            "INSERT INTO books (media_kind, added_at, updated_at) VALUES (?1, ?2, ?2)",
            params![kind_str(item.media_kind), timestamp],
        )?;
        let id = BookId(transaction.last_insert_rowid());
        write_metadata(&transaction, id, &item.metadata, false)?;

        // Referenced files keep their absolute path; library copies are
        // stored relative to the root.
        let (stored, copy) = if self.mode == LibraryMode::Referenced || options.in_place {
            (source, None)
        } else {
            let stem = item
                .path
                .file_stem()
                .map(|stem| stem.to_string_lossy())
                .unwrap_or_default();
            let wanted = self.pattern.render_with(&item.metadata, item.format, &stem);
            let relative = rename::import_target(&transaction, &self.root, &wanted)?;
            let target = self.root.join(&relative);
            copy_file(&item.path, &target)?;
            (path_str(&relative)?.to_owned(), Some(target))
        };
        let committed = transaction
            .execute(
                "INSERT INTO files (book_id, path, format, size, hash) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    id.0,
                    stored,
                    item.format.extension(),
                    to_i64(item.size),
                    item.hash
                ],
            )
            .map_err(Error::from)
            .and_then(|_| signature::store(&transaction, id, &item.signature))
            .and_then(|()| transaction.commit().map_err(Error::from));
        if let Err(error) = committed {
            if let Some(copy) = copy {
                if let Err(cleanup) = fs::remove_file(&copy) {
                    log::error!("could not remove {}: {cleanup}", copy.display());
                }
                remove_empty_parents(&self.root, &copy);
            }
            return Err(error);
        }

        if let Some(jpeg) = item.thumbnail {
            match fs::write(self.cover_file(id), jpeg) {
                Ok(()) => {
                    self.connection
                        .execute("UPDATE books SET has_cover = 1 WHERE id = ?1", [id.0])?;
                }
                Err(error) => log::warn!("cannot cache cover of book {id}: {error}"),
            }
        }
        Ok(Saved::Added(id))
    }
}

/// SQLite integers are signed; sizes never reach 2^63.
pub(crate) fn to_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// Inverse of [`to_i64`]; negative values (corrupt rows) become 0.
pub(crate) fn from_i64(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

enum Saved {
    Added(BookId),
    Duplicate(BookId, DuplicateReason),
}

/// What a file is compared with the library on, strongest first.
pub(super) struct MatchKeys {
    /// Content hash.
    hash: String,
    /// ISBN-13.
    isbn: Option<String>,
    /// Normalised title and first author.
    title_author: Option<String>,
}

impl MatchKeys {
    pub(super) fn new(hash: String, metadata: &BookMetadata) -> Self {
        Self {
            hash,
            isbn: metadata
                .isbn
                .as_ref()
                .map(|isbn| isbn.as_isbn13().to_owned()),
            title_author: text::match_key(
                metadata.title.as_deref(),
                metadata.authors.first().map(String::as_str),
            ),
        }
    }

    /// The keys to look up, in order: the hash always, the ISBN and the
    /// title and author only with `skip_duplicates`.
    pub(super) fn candidates(
        &self,
        skip_duplicates: bool,
    ) -> impl Iterator<Item = (DuplicateReason, &str)> {
        let metadata = [
            (DuplicateReason::SameIsbn, self.isbn.as_deref()),
            (
                DuplicateReason::SameTitleAndAuthor,
                self.title_author.as_deref(),
            ),
        ];
        std::iter::once((DuplicateReason::SameFile, self.hash.as_str())).chain(
            metadata
                .into_iter()
                .filter(move |_| skip_duplicates)
                .filter_map(|(reason, key)| Some((reason, key?))),
        )
    }
}

/// Reads everything needed from a file; runs on worker threads.
fn extract(path: &Path, options: &ImportOptions) -> Result<Extracted> {
    let size = fs::metadata(path)?.len();
    let hash = hash_file(path)?;
    let record = open_with_limits(path, options.limits)?;
    let metadata = record.metadata()?;
    let signature = signature::compute(&record);
    let thumbnail = match record.cover() {
        Ok(Some(cover)) => thumbnail::make(&cover.data, options.thumbnail_height)
            .map_err(|error| log::warn!("unreadable cover in {}: {error}", path.display()))
            .ok(),
        Ok(None) => None,
        Err(error) => {
            log::warn!("cannot read cover of {}: {error}", path.display());
            None
        }
    };
    Ok(Extracted {
        path: path.to_path_buf(),
        size,
        hash,
        format: record.format(),
        media_kind: record.media_kind(),
        metadata,
        thumbnail,
        signature,
    })
}

/// The match keys of a file, read like [`extract`] reads it but without the
/// cover and the content signature; runs on worker threads.
pub(super) fn identify(path: &Path, limits: Limits) -> Result<MatchKeys> {
    let hash = hash_file(path)?;
    let record = open_with_limits(path, limits)?;
    Ok(MatchKeys::new(hash, &record.metadata()?))
}

/// XXH3-128 of a file's content, as 32 hex digits.
pub(crate) fn hash_file(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = twox_hash::XxHash3_128::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.write(&buffer[..read]);
    }
    Ok(format!("{:032x}", hasher.finish_128()))
}

/// Copies through a temporary file so a crash never leaves a truncated book
/// under its final name.
fn copy_file(source: &Path, target: &Path) -> Result<()> {
    let parent = target
        .parent()
        .ok_or_else(|| Error::InvalidPath(target.to_path_buf()))?;
    fs::create_dir_all(parent)?;
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    let partial = parent.join(format!(".{name}.part"));
    fs::copy(source, &partial)?;
    fs::rename(&partial, target)?;
    Ok(())
}

/// Expands inputs into absolute file paths: folders are walked (hidden
/// entries skipped, symlinks not followed) keeping files accepted by
/// `include`; files given explicitly are always kept.
pub(crate) fn walk_files(
    inputs: &[PathBuf],
    include: impl Fn(&Path) -> bool,
    failures: &mut Vec<ImportFailure>,
) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for input in inputs {
        if input.is_file() {
            files.push(input.clone());
        } else if input.is_dir() {
            let walker = WalkDir::new(input)
                .follow_links(false)
                .into_iter()
                .filter_entry(|entry| {
                    entry.depth() == 0 || !entry.file_name().to_string_lossy().starts_with('.')
                });
            for entry in walker {
                match entry {
                    Ok(entry) if entry.file_type().is_file() && include(entry.path()) => {
                        files.push(entry.path().to_path_buf());
                    }
                    Ok(_) => {}
                    Err(error) => failures.push(ImportFailure {
                        path: input.clone(),
                        error: Error::Io(std::io::Error::other(error.to_string())),
                    }),
                }
            }
        } else {
            failures.push(ImportFailure {
                path: input.clone(),
                error: Error::Io(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "no such file or folder",
                )),
            });
        }
    }
    let mut absolute: Vec<PathBuf> = files
        .into_iter()
        .map(|path| fs::canonicalize(&path).unwrap_or(path))
        .collect();
    absolute.sort();
    absolute.dedup();
    absolute
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_options() {
        let options = ImportOptions::default();
        assert!(options.skip_duplicates);
        assert_eq!(options.thumbnail_height, 400);
        assert_eq!(options.limits, Limits::DEFAULT);
        assert!(!options.in_place);
    }

    #[test]
    fn test_hash_file_is_stable_hex() {
        let path = std::env::temp_dir().join(format!("exlibrust-hash-{}", std::process::id()));
        fs::write(&path, b"hello").unwrap();
        let hash = hash_file(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(hash.len(), 32);
        assert_eq!(
            hash,
            format!("{:032x}", twox_hash::XxHash3_128::oneshot(b"hello"))
        );
    }

    #[test]
    fn test_walk_files_reports_missing_inputs() {
        let mut failures = Vec::new();
        let files = walk_files(
            &[PathBuf::from("/nonexistent/folder")],
            |_| true,
            &mut failures,
        );
        assert!(files.is_empty());
        assert_eq!(failures.len(), 1);
    }
}
