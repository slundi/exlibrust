//! Library folder sync at start (`[library] sync_on_start`): a referenced
//! library imports the new books of its folder and flags the removed ones.

use exlibrust_core::{ImportProgress, ImportStage, LibraryMode};

use super::{App, Status, plural};
use crate::worker::{Request, SyncCounts};

impl App {
    /// Queues a sync of the library folder, shown like an import. Only a
    /// referenced library has a folder to sync; does nothing otherwise.
    pub fn start_sync(&mut self) {
        if self.library_mode != LibraryMode::Referenced || self.progress.is_some() {
            return;
        }
        self.requests.push(Request::SyncFolder);
        self.progress = Some(ImportProgress {
            stage: ImportStage::Scanning,
            done: 0,
            total: 0,
        });
    }

    /// Shows what the sync changed and reloads the list.
    pub(super) fn on_synced(&mut self, counts: SyncCounts) {
        self.progress = None;
        self.status = Some(Status {
            text: sync_text(counts),
            error: counts.failures > 0 || counts.missing > 0,
        });
        self.reload();
    }
}

/// Status line text of a sync: what changed, or that nothing did.
fn sync_text(counts: SyncCounts) -> String {
    let parts: Vec<String> = [
        (counts.added, "new book", ""),
        (counts.duplicates, "duplicate", " skipped"),
        (counts.relinked, "moved file", " re-linked"),
        (counts.restored, "file", " back"),
        (counts.missing, "file", " missing"),
        (counts.failures, "failure", " (see the log)"),
    ]
    .into_iter()
    .filter(|(count, _, _)| *count > 0)
    .map(|(count, noun, suffix)| format!("{count} {}{suffix}", plural(count, noun)))
    .collect();
    if parts.is_empty() {
        "Library folder up to date".to_owned()
    } else {
        format!("Library folder: {}", parts.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sync_text_lists_changes_or_up_to_date() {
        assert_eq!(
            sync_text(SyncCounts::default()),
            "Library folder up to date"
        );
        assert_eq!(
            sync_text(SyncCounts {
                added: 2,
                missing: 1,
                relinked: 1,
                ..SyncCounts::default()
            }),
            "Library folder: 2 new books, 1 moved file re-linked, 1 file missing"
        );
        assert_eq!(
            sync_text(SyncCounts {
                duplicates: 1,
                restored: 3,
                failures: 2,
                ..SyncCounts::default()
            }),
            "Library folder: 1 duplicate skipped, 3 files back, 2 failures (see the log)"
        );
    }
}
