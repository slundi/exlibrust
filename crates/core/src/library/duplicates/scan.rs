//! A whole duplicate scan: the content signatures the library lacks, then
//! the groups, with the progress of both stages.

use super::DuplicateGroup;
use crate::{Library, Limits, Result};

/// Stage of [`Library::scan_duplicates`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum ScanStage {
    /// Content signatures of the books imported before they existed
    /// ([`Library::update_signatures`]).
    Signatures,
    /// Opening the files of grouped books to rate each copy
    /// ([`Library::find_duplicates`]).
    Rating,
}

impl Library {
    /// Finds the duplicates of the library as the front-ends show them:
    /// computes the content signatures it lacks first
    /// ([`Library::update_signatures`]), so books imported before
    /// signatures existed are compared by content too, then groups the books
    /// ([`Library::find_duplicates`]), strongest groups first.
    ///
    /// `progress(stage, done, total)` follows both stages and is called
    /// from worker threads. A scan opens every file it signs or rates: run
    /// it on a connection of its own so the library stays usable meanwhile.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use exlibrust_core::{Library, Limits};
    ///
    /// let mut library = Library::open("/srv/books".as_ref())?;
    /// let groups = library.scan_duplicates(Limits::DEFAULT, &|stage, done, total| {
    ///     eprintln!("{stage:?} {done}/{total}");
    /// })?;
    /// println!("{} groups", groups.len());
    /// # Ok::<(), exlibrust_core::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Database errors.
    pub fn scan_duplicates(
        &mut self,
        limits: Limits,
        progress: &(dyn Fn(ScanStage, usize, usize) + Sync),
    ) -> Result<Vec<DuplicateGroup>> {
        let signed = self.update_signatures(limits, &|done, total| {
            progress(ScanStage::Signatures, done, total);
        })?;
        if signed > 0 {
            log::info!("content signatures computed for {signed} books");
        }
        self.find_duplicates(limits, &|done, total| {
            progress(ScanStage::Rating, done, total);
        })
    }
}
