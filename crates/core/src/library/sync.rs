//! Keeping a referenced library in step with its folder: removed files are
//! flagged, moved ones re-linked and new books imported.

use std::{collections::HashSet, path::PathBuf, slice};

use super::{
    BookId, FileCheck, ImportOptions, ImportProgress, ImportReport, ImportStage, Library,
    LibraryMode, import::walk_files,
};
use crate::{BookFormat, Result};

/// Outcome of [`Library::sync_folder`].
#[derive(Debug, Default)]
pub struct SyncReport {
    /// Files still missing, and files back since the last check.
    pub files: FileCheck,
    /// Missing files found elsewhere in the folder (same size and content),
    /// re-linked to their new path.
    pub relinked: Vec<(BookId, PathBuf)>,
    /// Books of the folder that were not in the library yet.
    pub import: ImportReport,
}

impl SyncReport {
    /// Whether the library and its folder were already in step: no new,
    /// missing, restored or moved file, and no failure.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.missing.is_empty()
            && self.files.restored.is_empty()
            && self.relinked.is_empty()
            && self.import.added.is_empty()
            && self.import.duplicates.is_empty()
            && self.import.failures.is_empty()
    }
}

impl Library {
    /// Brings a [`LibraryMode::Referenced`] library in step with the files
    /// of its folder: [`Library::check_files`] flags removed files, missing
    /// files moved elsewhere in the folder are re-linked
    /// ([`Library::relocate_missing`]), then the book files whose path is not
    /// in the library yet are imported (files already known are not read
    /// again). Hidden entries, the catalogue included, are skipped.
    ///
    /// A managed library's folder holds its own copies: there only the file
    /// check runs.
    ///
    /// # Errors
    ///
    /// Database errors; per-file import problems go to the report.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn main() -> exlibrust_core::Result<()> {
    /// use exlibrust_core::{ImportOptions, Library};
    ///
    /// let mut library = Library::open("/home/me/Books".as_ref())?;
    /// let report = library.sync_folder(&ImportOptions::default(), &|_| {})?;
    /// println!("{} new books", report.import.added.len());
    /// # Ok(())
    /// # }
    /// ```
    pub fn sync_folder(
        &mut self,
        options: &ImportOptions,
        progress: &(dyn Fn(ImportProgress) + Sync),
    ) -> Result<SyncReport> {
        let mut report = SyncReport::default();
        progress(ImportProgress {
            stage: ImportStage::Scanning,
            done: 0,
            total: 0,
        });
        report.files = self.check_files()?;
        if self.mode != LibraryMode::Referenced {
            return Ok(report);
        }
        let root = self.root.clone();
        if !report.files.missing.is_empty() {
            report.relinked = self.relocate_missing(slice::from_ref(&root))?;
            if !report.relinked.is_empty() {
                report.files.missing = self.check_files()?.missing;
            }
        }

        let known: HashSet<PathBuf> = self
            .connection
            .prepare("SELECT path FROM files")?
            .query_map([], |row| row.get::<_, String>(0))?
            .map(|stored| stored.map(|stored| root.join(stored)))
            .collect::<rusqlite::Result<_>>()?;
        let files: Vec<PathBuf> = walk_files(
            slice::from_ref(&root),
            |path| BookFormat::from_path(path).is_ok(),
            &mut report.import.failures,
        )
        .into_iter()
        .filter(|path| !known.contains(path))
        .collect();
        log::info!(
            "sync of {}: {} new files, {} missing",
            root.display(),
            files.len(),
            report.files.missing.len()
        );
        self.import_files(files, options, progress, &mut report.import);
        Ok(report)
    }
}
