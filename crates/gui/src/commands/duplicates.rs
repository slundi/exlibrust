//! Duplicate commands: the scan on a connection of its own (it opens every
//! grouped file, so browsing goes on), with the progress of both stages over
//! a [`Channel`]; merge dry runs, merges and dismissals.

use anyhow::{Context, Result};
use exlibrust_core::{BookId, DuplicateGroup, MergeOthers, MergePlan, ScanStage};
use serde::Serialize;
use tauri::{State, ipc::Channel};

use crate::{
    error::CommandError,
    state::{AppState, blocking, reporter},
};

/// Progress of a duplicate scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ScanProgress {
    /// Signatures, then grouping.
    pub stage: ScanStage,
    /// Items done in this stage.
    pub done: usize,
    /// Items in this stage.
    pub total: usize,
}

/// Computes the missing content signatures, then finds the groups.
pub fn scan(
    state: &AppState,
    progress: &(dyn Fn(ScanProgress) + Sync),
) -> Result<Vec<DuplicateGroup>> {
    let groups = state
        .connection()?
        .scan_duplicates(state.import.limits, &|stage, done, total| {
            progress(ScanProgress { stage, done, total });
        })
        .context("cannot look for duplicates")?;
    log::info!("{} groups of duplicates", groups.len());
    Ok(groups)
}

/// Finds the duplicates, reporting progress on `on_progress`.
#[tauri::command]
pub async fn scan_duplicates(
    state: State<'_, AppState>,
    on_progress: Channel<ScanProgress>,
) -> Result<Vec<DuplicateGroup>, CommandError> {
    let state = state.inner().clone();
    blocking(move || scan(&state, &reporter(on_progress))).await
}

/// What merging `others` into `keep` would do (nothing is changed).
#[tauri::command]
pub async fn plan_merge(
    state: State<'_, AppState>,
    keep: BookId,
    others: Vec<BookId>,
    action: MergeOthers,
) -> Result<MergePlan, CommandError> {
    let state = state.inner().clone();
    blocking(move || Ok(state.library()?.plan_merge(keep, &others, action)?)).await
}

/// Merges `others` into `keep`.
#[tauri::command]
pub async fn merge_books(
    state: State<'_, AppState>,
    keep: BookId,
    others: Vec<BookId>,
    action: MergeOthers,
) -> Result<MergePlan, CommandError> {
    let state = state.inner().clone();
    blocking(move || {
        let plan = state.library()?.merge_books(keep, &others, action)?;
        log::info!("merged books {others:?} into book {keep} ({action:?})");
        Ok(plan)
    })
    .await
}

/// Marks books as not duplicates of each other ("keep both"); answers how
/// many pairs were dismissed.
#[tauri::command]
pub async fn dismiss_duplicates(
    state: State<'_, AppState>,
    ids: Vec<BookId>,
) -> Result<usize, CommandError> {
    let state = state.inner().clone();
    blocking(move || Ok(state.library()?.dismiss_duplicates(&ids)?)).await
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::Mutex};

    use exlibrust_core::{ImportOptions, RemoveFiles};

    use super::*;
    use crate::test_support::Fixture;

    #[test]
    fn test_scan_groups_a_copy_and_merges_it() {
        let fixture = Fixture::new("duplicates-scan");
        // The same CBZ with an extra byte at the end: another file, the same
        // pages.
        let copy = fixture.dir.join("copy.cbz");
        let original = fixture
            .state
            .library()
            .unwrap()
            .book(fixture.comic)
            .unwrap()
            .files[0]
            .path
            .clone();
        let mut data = fs::read(original).unwrap();
        data.push(0);
        fs::write(&copy, data).unwrap();
        let options = ImportOptions {
            skip_duplicates: false,
            ..fixture.state.import
        };
        let report = fixture
            .state
            .library()
            .unwrap()
            .import(&[copy], &options, &|_| {})
            .unwrap();
        let other = report.added[0];

        let stages = Mutex::new(Vec::new());
        let groups = scan(&fixture.state, &|progress| {
            stages.lock().unwrap().push(progress.stage);
        })
        .unwrap();
        assert_eq!(groups.len(), 1);
        let ids: Vec<BookId> = groups[0].copies.iter().map(|copy| copy.book.id).collect();
        assert!(ids.contains(&fixture.comic) && ids.contains(&other));
        assert!(
            stages
                .into_inner()
                .unwrap()
                .contains(&ScanStage::Signatures)
        );

        let action = MergeOthers::Remove(RemoveFiles::Keep);
        let plan = fixture
            .state
            .library()
            .unwrap()
            .plan_merge(fixture.comic, &[other], action)
            .unwrap();
        assert_eq!(plan.removed, [other]);
        assert_eq!(
            fixture
                .state
                .library()
                .unwrap()
                .dismiss_duplicates(&ids)
                .unwrap(),
            1
        );
        assert!(scan(&fixture.state, &|_| {}).unwrap().is_empty());
    }
}
