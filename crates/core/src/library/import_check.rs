//! Dry run of an import: which files would be added, which ones the library
//! already holds and why, without writing anything.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use rayon::prelude::*;

use super::{
    Library,
    import::{
        Duplicate, DuplicateReason, ImportFailure, ImportOptions, ImportProgress, ImportStage,
        identify, walk_files,
    },
};
use crate::{BookFormat, Result};

/// A checked file that is the same book as another checked file: an import
/// would add the first one only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repeated {
    /// File that would be skipped.
    pub path: PathBuf,
    /// The earlier file it repeats, which would be added.
    pub first: PathBuf,
    /// How they match.
    pub reason: DuplicateReason,
}

/// Outcome of [`Library::check_import`].
#[derive(Debug, Default)]
pub struct ImportCheck {
    /// Files an import would add, in input order.
    pub new: Vec<PathBuf>,
    /// Files an import would skip as duplicates of books of the library.
    pub duplicates: Vec<Duplicate>,
    /// Files an import would skip as repeating another checked file.
    pub repeated: Vec<Repeated>,
    /// Files or folders that cannot be read (an import would fail on them).
    pub failures: Vec<ImportFailure>,
}

impl Library {
    /// What [`Library::import`] would do with `inputs` and `options`,
    /// without changing anything: files are walked and matched the same way
    /// (same file, then ISBN and title + first author when
    /// [`ImportOptions::skip_duplicates`] is on), including against the
    /// files checked before them. Covers and content signatures are not
    /// read, so it is quicker than an import. `progress` reports the
    /// scanning and reading stages, from worker threads.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use exlibrust_core::{ImportOptions, Library};
    ///
    /// let library = Library::open("/srv/books".as_ref())?;
    /// let check =
    ///     library.check_import(&["/media/usb".into()], &ImportOptions::default(), &|_| {})?;
    /// for duplicate in &check.duplicates {
    ///     println!("{} is book {}", duplicate.path.display(), duplicate.existing);
    /// }
    /// println!("{} new files", check.new.len());
    /// # Ok::<(), exlibrust_core::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Database errors; unreadable files are listed in
    /// [`ImportCheck::failures`].
    pub fn check_import(
        &self,
        inputs: &[PathBuf],
        options: &ImportOptions,
        progress: &(dyn Fn(ImportProgress) + Sync),
    ) -> Result<ImportCheck> {
        let mut check = ImportCheck::default();
        progress(ImportProgress {
            stage: ImportStage::Scanning,
            done: 0,
            total: 0,
        });
        let files = walk_files(
            inputs,
            |path| BookFormat::from_path(path).is_ok(),
            &mut check.failures,
        );
        let total = files.len();
        let done = AtomicUsize::new(0);
        let identified: Vec<_> = files
            .into_par_iter()
            .map(|path| {
                let keys = identify(&path, options.limits);
                progress(ImportProgress {
                    stage: ImportStage::Reading,
                    done: done.fetch_add(1, Ordering::Relaxed) + 1,
                    total,
                });
                (path, keys)
            })
            .collect();

        // Keys of the files that would be added, as an import would have
        // saved them by the time it reaches the next file.
        let mut added: HashMap<(DuplicateReason, String), PathBuf> = HashMap::new();
        for (path, keys) in identified {
            let keys = match keys {
                Ok(keys) => keys,
                Err(error) => {
                    check.failures.push(ImportFailure { path, error });
                    continue;
                }
            };
            let mut skipped = false;
            for (reason, key) in keys.candidates(options.skip_duplicates) {
                if let Some(existing) = self.lookup(reason, key)? {
                    check.duplicates.push(Duplicate {
                        path: path.clone(),
                        existing,
                        reason,
                    });
                    skipped = true;
                    break;
                }
                if let Some(first) = added.get(&(reason, key.to_owned())) {
                    check.repeated.push(Repeated {
                        path: path.clone(),
                        first: first.clone(),
                        reason,
                    });
                    skipped = true;
                    break;
                }
            }
            if !skipped {
                for (reason, key) in keys.candidates(options.skip_duplicates) {
                    added
                        .entry((reason, key.to_owned()))
                        .or_insert_with(|| path.clone());
                }
                check.new.push(path);
            }
        }
        log::info!(
            "import check: {} new, {} in the library, {} repeated, {} failures",
            check.new.len(),
            check.duplicates.len(),
            check.repeated.len(),
            check.failures.len()
        );
        Ok(check)
    }
}
