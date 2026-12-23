//! Imports and folder syncs, on a connection of their own (SQLite WAL) so
//! browsing goes on, with progress over a [`Channel`]; the file and folder
//! pickers of the import dialog.

use std::path::PathBuf;

use anyhow::Result;
use exlibrust_core::{BookFormat, BookId, Duplicate, ImportOptions, ImportProgress};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, DragDropEvent, Runtime, State, ipc::Channel};
use tauri_plugin_dialog::DialogExt;

use crate::{
    commands::library::BookPath,
    error::CommandError,
    state::{AppState, blocking, lock, reporter},
};

/// A file that could not be imported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    /// The file.
    pub path: PathBuf,
    /// Why.
    pub error: String,
}

/// What an import did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Imported {
    /// New books.
    pub added: Vec<BookId>,
    /// Files skipped as copies of books in the library.
    pub duplicates: Vec<Duplicate>,
    /// Files that could not be read.
    pub failures: Vec<Failure>,
}

/// What a folder sync did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Synced {
    /// The new files' import.
    pub import: Imported,
    /// Files not found.
    pub missing: Vec<BookPath>,
    /// Files found again.
    pub restored: usize,
    /// Moved files found at their new place.
    pub relinked: Vec<BookPath>,
}

/// What the import picker chooses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    /// Book files.
    Files,
    /// Folders (scanned recursively).
    Folders,
}

/// Imports `paths` (files or folders) with the configured options;
/// `in_place` keeps files where they are in a managed library.
pub fn import(
    state: &AppState,
    paths: &[PathBuf],
    in_place: bool,
    progress: &(dyn Fn(ImportProgress) + Sync),
) -> Result<Imported> {
    let mut library = state.connection()?;
    let options = ImportOptions {
        in_place,
        ..state.import
    };
    log::info!("import of {paths:?} started");
    let report = library.import(paths, &options, progress)?;
    let imported = Imported {
        added: report.added,
        duplicates: report.duplicates,
        failures: failures(report.failures),
    };
    log::info!(
        "import finished: {} added, {} duplicates, {} failures",
        imported.added.len(),
        imported.duplicates.len(),
        imported.failures.len()
    );
    Ok(imported)
}

/// Syncs a referenced library with its folder.
pub fn sync(state: &AppState, progress: &(dyn Fn(ImportProgress) + Sync)) -> Result<Synced> {
    let mut library = state.connection()?;
    let report = library.sync_folder(&state.import, progress)?;
    let paths = |list: Vec<(BookId, PathBuf)>| {
        list.into_iter()
            .map(|(book, path)| BookPath { book, path })
            .collect::<Vec<_>>()
    };
    let synced = Synced {
        import: Imported {
            added: report.import.added,
            duplicates: report.import.duplicates,
            failures: failures(report.import.failures),
        },
        missing: paths(report.files.missing),
        restored: report.files.restored.len(),
        relinked: paths(report.relinked),
    };
    log::info!(
        "library folder synced: {} added, {} missing, {} relinked",
        synced.import.added.len(),
        synced.missing.len(),
        synced.relinked.len()
    );
    Ok(synced)
}

fn failures(list: Vec<exlibrust_core::ImportFailure>) -> Vec<Failure> {
    list.into_iter()
        .map(|failure| {
            log::warn!(
                "cannot import {}: {}",
                failure.path.display(),
                failure.error
            );
            Failure {
                path: failure.path,
                error: failure.error.to_string(),
            }
        })
        .collect()
}

/// Imports files or folders, reporting progress on `on_progress`.
#[tauri::command]
pub async fn import_books(
    state: State<'_, AppState>,
    paths: Vec<PathBuf>,
    in_place: bool,
    on_progress: Channel<ImportProgress>,
) -> Result<Imported, CommandError> {
    let state = state.inner().clone();
    blocking(move || import(&state, &paths, in_place, &reporter(on_progress))).await
}

/// Syncs the library with its folder, reporting progress on `on_progress`.
#[tauri::command]
pub async fn sync_folder(
    state: State<'_, AppState>,
    on_progress: Channel<ImportProgress>,
) -> Result<Synced, CommandError> {
    let state = state.inner().clone();
    blocking(move || sync(&state, &reporter(on_progress))).await
}

/// Asks for book files or folders to import (empty when cancelled). The
/// dialog runs on the Rust side: the webview has no dialog permission.
#[tauri::command]
pub async fn pick_import_paths<R: Runtime>(
    app: AppHandle<R>,
    pick: Pick,
) -> Result<Vec<PathBuf>, CommandError> {
    blocking(move || {
        let extensions: Vec<&str> = BookFormat::ALL
            .iter()
            .map(|format| format.extension())
            .collect();
        let dialog = app.dialog().file().set_title("Import into the library");
        let picked = match pick {
            Pick::Files => dialog
                .add_filter("Books and comics", &extensions)
                .blocking_pick_files(),
            Pick::Folders => dialog.blocking_pick_folders(),
        };
        Ok(picked
            .unwrap_or_default()
            .into_iter()
            .filter_map(|path| {
                path.into_path()
                    .inspect_err(|error| log::warn!("picked path unusable: {error}"))
                    .ok()
            })
            .collect())
    })
    .await
}

/// Files dragged over the window, as the front-end hears of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DropEvent {
    /// Files are dragged over the window (highlight the drop zone).
    Enter {
        /// The dragged files.
        paths: Vec<PathBuf>,
    },
    /// The drag left the window or was cancelled.
    Leave,
    /// Files were dropped (offer to import them).
    Drop {
        /// The dropped files and folders.
        paths: Vec<PathBuf>,
    },
}

/// Forwards a drag and drop event of the window to the channel of
/// [`watch_drops`], if any. Paths come from the window, not from the page.
pub fn forward_drop(state: &AppState, event: &DragDropEvent) {
    let event = match event {
        DragDropEvent::Enter { paths, .. } => DropEvent::Enter {
            paths: paths.clone(),
        },
        DragDropEvent::Drop { paths, .. } => DropEvent::Drop {
            paths: paths.clone(),
        },
        DragDropEvent::Leave => DropEvent::Leave,
        _ => return,
    };
    let Ok(drops) = lock(&state.drops) else {
        return;
    };
    if let Some(channel) = drops.as_ref()
        && let Err(error) = channel.send(event)
    {
        log::debug!("drop not delivered: {error}");
    }
}

/// Reports the files dragged over and dropped on the window on `on_drop`
/// (replacing an earlier channel). The webview gets no event permission.
#[tauri::command]
pub fn watch_drops(
    state: State<'_, AppState>,
    on_drop: Channel<DropEvent>,
) -> Result<(), CommandError> {
    *lock(&state.drops)? = Some(on_drop);
    Ok(())
}

/// Asks for one folder (`None` when cancelled), e.g. where a rename moves
/// the files outside the library.
#[tauri::command]
pub async fn pick_folder<R: Runtime>(
    app: AppHandle<R>,
    title: String,
) -> Result<Option<PathBuf>, CommandError> {
    blocking(move || {
        Ok(app
            .dialog()
            .file()
            .set_title(title)
            .blocking_pick_folder()
            .and_then(|path| {
                path.into_path()
                    .inspect_err(|error| log::warn!("picked path unusable: {error}"))
                    .ok()
            }))
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::Mutex};

    use exlibrust_core::{DuplicateReason, ImportStage};

    use super::*;
    use crate::test_support::Fixture;

    #[test]
    fn test_import_reports_progress_and_duplicates() {
        let fixture = Fixture::new("import-again");
        let stages = Mutex::new(Vec::new());
        let imported = import(
            &fixture.state,
            &[fixture.dir.join("sources")],
            false,
            &|progress| stages.lock().unwrap().push(progress.stage),
        )
        .unwrap();
        assert!(imported.added.is_empty());
        assert_eq!(imported.duplicates.len(), 2);
        assert!(
            imported
                .duplicates
                .iter()
                .all(|duplicate| duplicate.reason == DuplicateReason::SameFile)
        );
        assert!(
            stages
                .into_inner()
                .unwrap()
                .contains(&ImportStage::Scanning)
        );
    }

    #[test]
    fn test_import_lists_unreadable_files() {
        let fixture = Fixture::new("import-broken");
        let broken = fixture.dir.join("broken.epub");
        fs::write(&broken, b"not a zip").unwrap();
        let imported = import(
            &fixture.state,
            std::slice::from_ref(&broken),
            false,
            &|_| {},
        )
        .unwrap();
        assert_eq!(imported.failures.len(), 1);
        assert_eq!(imported.failures[0].path, broken);
        let json = serde_json::to_value(&imported).unwrap();
        assert!(json["failures"][0]["error"].is_string());
    }

    #[test]
    fn test_sync_finds_nothing_new_in_a_managed_library() {
        let fixture = Fixture::new("import-sync");
        let synced = sync(&fixture.state, &|_| {}).unwrap();
        assert!(synced.import.added.is_empty());
        assert!(synced.missing.is_empty());
    }

    #[test]
    fn test_drops_reach_the_watching_channel() {
        let fixture = Fixture::new("import-drops");
        let event = DragDropEvent::Drop {
            paths: vec!["/books/a.epub".into()],
            position: tauri::PhysicalPosition::new(0.0, 0.0),
        };
        // Nobody watches yet: dropped silently.
        forward_drop(&fixture.state, &event);
        let received = std::sync::Arc::new(Mutex::new(Vec::new()));
        let sink = std::sync::Arc::clone(&received);
        *fixture.state.drops.lock().unwrap() = Some(Channel::new(move |body| {
            if let tauri::ipc::InvokeResponseBody::Json(json) = body {
                sink.lock().unwrap().push(json);
            }
            Ok(())
        }));
        forward_drop(&fixture.state, &event);
        forward_drop(&fixture.state, &DragDropEvent::Leave);
        forward_drop(
            &fixture.state,
            &DragDropEvent::Over {
                position: tauri::PhysicalPosition::new(1.0, 1.0),
            },
        );
        let received = received.lock().unwrap();
        assert_eq!(received.len(), 2);
        assert_eq!(received[0], r#"{"kind":"drop","paths":["/books/a.epub"]}"#);
        assert_eq!(received[1], r#"{"kind":"leave"}"#);
    }

    #[test]
    fn test_pick_reads_snake_case() {
        let pick: Pick = serde_json::from_str("\"folders\"").unwrap();
        assert_eq!(pick, Pick::Folders);
    }
}
