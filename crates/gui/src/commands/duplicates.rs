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

/// A group as the duplicates screen shows it: the points of each quality
/// reason, which the core group leaves to [`QualityReason::points`].
///
/// [`QualityReason::points`]: exlibrust_core::QualityReason::points
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Group {
    /// The group.
    #[serde(flatten)]
    pub group: DuplicateGroup,
    /// Points of each reason of each copy, in the same order.
    pub points: Vec<Vec<i32>>,
}

impl From<DuplicateGroup> for Group {
    fn from(group: DuplicateGroup) -> Self {
        let points = group
            .copies
            .iter()
            .map(|copy| {
                copy.quality
                    .reasons
                    .iter()
                    .map(|reason| reason.points())
                    .collect()
            })
            .collect();
        Self { group, points }
    }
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
) -> Result<Vec<Group>, CommandError> {
    let state = state.inner().clone();
    blocking(move || {
        let groups = scan(&state, &reporter(on_progress))?;
        Ok(groups.into_iter().map(Group::from).collect())
    })
    .await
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

    #[test]
    fn test_groups_carry_the_points_of_each_reason() {
        let fixture = Fixture::new("duplicates-points");
        let mut library = fixture.state.library().unwrap();
        let original = library.book(fixture.comic).unwrap().files[0].path.clone();
        let copy = fixture.dir.join("same.cbz");
        let mut data = fs::read(original).unwrap();
        data.push(0);
        fs::write(&copy, data).unwrap();
        let options = ImportOptions {
            skip_duplicates: false,
            ..fixture.state.import
        };
        library.import(&[copy], &options, &|_| {}).unwrap();
        drop(library);
        let groups = scan(&fixture.state, &|_| {}).unwrap();
        let group = Group::from(groups[0].clone());
        assert_eq!(group.points.len(), group.group.copies.len());
        for (copy, points) in group.group.copies.iter().zip(&group.points) {
            let expected: Vec<i32> = copy
                .quality
                .reasons
                .iter()
                .map(|reason| reason.points())
                .collect();
            assert_eq!(points, &expected);
            assert!(!points.is_empty());
        }
        let json = serde_json::to_value(&group).unwrap();
        assert!(json["confidence"].is_string());
        assert!(json["copies"].is_array());
        assert_eq!(
            json["points"][0].as_array().unwrap().len(),
            group.points[0].len()
        );
    }
}
