//! Library commands: listing (search as you type, sort), one book, edits,
//! locks, bulk edits, removal, file checks, renames and metadata written
//! back into EPUB files.

use std::path::PathBuf;

use anyhow::{Context, Result};
use exlibrust_core::{
    Book, BookFormat, BookId, BookMetadata, BookQuery, BookSummary, BulkEdit, FieldSet, FileRename,
    LibraryMode, RemoveFiles, RenameOptions,
};
use serde::Serialize;
use tauri::{State, ipc::Channel};

use crate::{
    error::CommandError,
    state::{AppState, Generated, Stream, blocking, generated, reporter},
    theme::{CssColours, css_colours},
};

/// What the front-end needs at start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryInfo {
    /// Library folder.
    pub root: PathBuf,
    /// Managed or referenced.
    pub mode: LibraryMode,
    /// Start a folder sync now (`[library] sync_on_start`).
    pub sync_on_start: bool,
    /// The online providers can be asked.
    pub online: bool,
    /// `[online] offline`: providers answer from the cache only.
    pub offline: bool,
    /// `[reader]` layout settings.
    pub reader: ReaderSettings,
    /// `[colours]` roles as CSS colours.
    pub colours: CssColours,
}

/// `[reader]` settings the GUI reader starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ReaderSettings {
    /// Widest text column, in characters (0: no limit).
    pub max_width: u16,
    /// Margin on each side, in characters.
    pub margin: u16,
    /// A rule between EPUB pages.
    pub page_separator: bool,
}

/// What a bulk edit changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BulkEdited {
    /// Books whose metadata changed.
    pub changed: Vec<BookId>,
    /// Files renamed after the change (managed books).
    pub renamed: Vec<FileRename>,
}

/// A missing or restored file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BookPath {
    /// Its book.
    pub book: BookId,
    /// The file.
    pub path: PathBuf,
}

/// Result of a file check.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FilesChecked {
    /// Files not found.
    pub missing: Vec<BookPath>,
    /// Files found again.
    pub restored: Vec<BookPath>,
}

/// The moves a rename would make.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RenamePlan {
    /// The library's rename pattern.
    pub pattern: String,
    /// Planned moves (old → new path).
    pub renames: Vec<FileRename>,
    /// Files of these books outside the library: moved only under a chosen
    /// folder.
    pub referenced: usize,
}

/// Progress of a job over many books.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Count {
    /// Books done.
    pub done: usize,
    /// Books in the job.
    pub total: usize,
}

/// What writing metadata into many EPUB files did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct WriteCounts {
    /// Files written.
    pub written: usize,
    /// Books without an EPUB file on disk.
    pub skipped: usize,
    /// Failures (logged).
    pub failed: usize,
}

/// Library folder, mode and the settings the front-end starts with.
pub fn info(state: &AppState) -> LibraryInfo {
    // Plain data: a panic elsewhere cannot leave it half written.
    let live = state
        .live
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    LibraryInfo {
        root: state.root.clone(),
        mode: state.mode,
        sync_on_start: state.sync_on_start,
        online: state.online.is_some(),
        offline: state
            .online
            .as_ref()
            .is_some_and(|online| online.client.options().offline),
        reader: ReaderSettings {
            max_width: live.reader.max_width,
            margin: live.reader.margin,
            page_separator: live.reader.page_separator,
        },
        colours: css_colours(&live.colours),
    }
}

/// The books matching `query`, unless a newer listing was asked for.
pub fn list(
    state: &AppState,
    query: &BookQuery,
    generation: u64,
) -> Result<Generated<Vec<BookSummary>>> {
    generated(&state.generations, Stream::Books, generation, || {
        Ok(state.library()?.books(query)?)
    })
}

/// Checks every file of the library.
pub fn check(state: &AppState) -> Result<FilesChecked> {
    let check = state.library()?.check_files()?;
    let paths = |list: Vec<(BookId, PathBuf)>| {
        list.into_iter()
            .map(|(book, path)| BookPath { book, path })
            .collect()
    };
    for (id, path) in &check.missing {
        log::warn!("book {id}: missing file {}", path.display());
    }
    Ok(FilesChecked {
        missing: paths(check.missing),
        restored: paths(check.restored),
    })
}

/// The moves renaming `ids` would make; files outside the library go under
/// `folder` when one is given.
pub fn plan_renames(
    state: &AppState,
    ids: &[BookId],
    folder: Option<PathBuf>,
) -> Result<RenamePlan> {
    let library = state.library()?;
    let options = RenameOptions {
        referenced_root: folder,
    };
    let renames = library.plan_renames(ids, &options)?;
    let mut referenced = 0;
    for id in ids {
        referenced += library
            .book(*id)?
            .files
            .iter()
            .filter(|file| !file.managed)
            .count();
    }
    Ok(RenamePlan {
        pattern: library.pattern().as_str().to_owned(),
        renames,
        referenced,
    })
}

/// Writes the library metadata of a book into its EPUB file.
pub fn write_one(state: &AppState, id: BookId) -> Result<PathBuf> {
    let path = state
        .library()?
        .write_metadata_to_file(id, state.import.limits)
        .context("cannot write the metadata into the file")?;
    log::info!("book {id}: metadata written into {}", path.display());
    Ok(path)
}

/// Writes the library metadata into the EPUB file of each book, the
/// library locked one book at a time so browsing goes on. Books without an
/// EPUB file on disk are skipped; failures are logged and counted.
pub fn write_many(
    state: &AppState,
    ids: &[BookId],
    progress: &(dyn Fn(Count) + Sync),
) -> Result<WriteCounts> {
    let mut counts = WriteCounts::default();
    for (done, id) in ids.iter().enumerate() {
        let mut library = state.library()?;
        let has_epub = library.book(*id).is_ok_and(|book| {
            book.files
                .iter()
                .any(|file| file.format == BookFormat::Epub && !file.missing)
        });
        if has_epub {
            match library.write_metadata_to_file(*id, state.import.limits) {
                Ok(path) => {
                    log::info!("book {id}: metadata written into {}", path.display());
                    counts.written += 1;
                }
                Err(error) => {
                    log::warn!("book {id}: cannot write the metadata into the file: {error}");
                    counts.failed += 1;
                }
            }
        } else {
            counts.skipped += 1;
        }
        drop(library);
        progress(Count {
            done: done + 1,
            total: ids.len(),
        });
    }
    log::info!("metadata written into many files: {counts:?}");
    Ok(counts)
}

/// Library folder, mode, start-up sync and reader settings.
#[tauri::command]
pub fn library_info(state: State<'_, AppState>) -> LibraryInfo {
    info(&state)
}

/// The books matching `query`; `value` is `null` when a newer listing
/// (higher `generation`) was asked for meanwhile.
#[tauri::command]
pub async fn books(
    state: State<'_, AppState>,
    query: BookQuery,
    generation: u64,
) -> Result<Generated<Vec<BookSummary>>, CommandError> {
    let state = state.inner().clone();
    state.generations.begin(Stream::Books, generation);
    blocking(move || list(&state, &query, generation)).await
}

/// Everything the library knows about a book.
#[tauri::command]
pub async fn book(state: State<'_, AppState>, id: BookId) -> Result<Book, CommandError> {
    let state = state.inner().clone();
    blocking(move || Ok(state.library()?.book(id)?)).await
}

/// Replaces the metadata of a book and its locked fields.
#[tauri::command]
pub async fn save_metadata(
    state: State<'_, AppState>,
    id: BookId,
    metadata: BookMetadata,
    locked: FieldSet,
) -> Result<(), CommandError> {
    let state = state.inner().clone();
    blocking(move || Ok(state.library()?.set_metadata(id, &metadata, locked)?)).await
}

/// Sets the fields protected from automatic updates.
#[tauri::command]
pub async fn set_locked(
    state: State<'_, AppState>,
    id: BookId,
    locked: FieldSet,
) -> Result<(), CommandError> {
    let state = state.inner().clone();
    blocking(move || Ok(state.library()?.set_locked(id, locked)?)).await
}

/// Edits many books at once.
#[tauri::command]
pub async fn bulk_edit(
    state: State<'_, AppState>,
    ids: Vec<BookId>,
    edit: BulkEdit,
) -> Result<BulkEdited, CommandError> {
    let state = state.inner().clone();
    blocking(move || {
        let report = state.library()?.bulk_edit(&ids, &edit)?;
        Ok(BulkEdited {
            changed: report.changed,
            renamed: report.renamed,
        })
    })
    .await
}

/// Removes a book, keeping or deleting its files.
#[tauri::command]
pub async fn remove_book(
    state: State<'_, AppState>,
    id: BookId,
    files: RemoveFiles,
) -> Result<(), CommandError> {
    let state = state.inner().clone();
    blocking(move || Ok(state.library()?.remove(id, files)?)).await
}

/// Looks for missing files (and files back in place).
#[tauri::command]
pub async fn check_files(state: State<'_, AppState>) -> Result<FilesChecked, CommandError> {
    let state = state.inner().clone();
    blocking(move || check(&state)).await
}

/// The moves renaming the books would make (a dry run).
#[tauri::command]
pub async fn rename_preview(
    state: State<'_, AppState>,
    ids: Vec<BookId>,
    folder: Option<PathBuf>,
) -> Result<RenamePlan, CommandError> {
    let state = state.inner().clone();
    blocking(move || plan_renames(&state, &ids, folder)).await
}

/// Renames the files of the books after the library's pattern.
#[tauri::command]
pub async fn rename_files(
    state: State<'_, AppState>,
    ids: Vec<BookId>,
    folder: Option<PathBuf>,
) -> Result<Vec<FileRename>, CommandError> {
    let state = state.inner().clone();
    blocking(move || {
        let options = RenameOptions {
            referenced_root: folder,
        };
        Ok(state.library()?.rename_files(&ids, &options)?)
    })
    .await
}

/// Writes the library metadata of a book into its EPUB file.
#[tauri::command]
pub async fn write_metadata(
    state: State<'_, AppState>,
    id: BookId,
) -> Result<PathBuf, CommandError> {
    let state = state.inner().clone();
    blocking(move || write_one(&state, id)).await
}

/// Writes the library metadata into the EPUB files of many books,
/// reporting progress on `on_progress`.
#[tauri::command]
pub async fn write_metadata_many(
    state: State<'_, AppState>,
    ids: Vec<BookId>,
    on_progress: Channel<Count>,
) -> Result<WriteCounts, CommandError> {
    let state = state.inner().clone();
    blocking(move || write_many(&state, &ids, &reporter(on_progress))).await
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use exlibrust_core::SortKey;

    use super::*;
    use crate::test_support::Fixture;

    #[test]
    fn test_info_describes_the_library() {
        let fixture = Fixture::new("library-info");
        let info = info(&fixture.state);
        assert_eq!(info.root, fixture.state.root);
        assert_eq!(info.mode, LibraryMode::Managed);
        assert!(info.online);
        let json = serde_json::to_value(&info).unwrap();
        assert_eq!(json["mode"], "managed");
        assert_eq!(json["reader"]["max_width"], info.reader.max_width);
    }

    #[test]
    fn test_info_reports_offline_mode() {
        use exlibrust_core::Config;

        let fixture = Fixture::new("library-offline");
        assert!(info(&fixture.state).offline);
        let mut config = Config::new().unwrap();
        config.library_path = fixture.state.root.join("without-online");
        let state = AppState::new(config, None).unwrap();
        let info = info(&state);
        assert!(!info.online);
        assert!(!info.offline);
    }

    #[test]
    fn test_list_searches_and_drops_stale_listings() {
        let fixture = Fixture::new("library-list");
        let query = BookQuery {
            search: Some("dune".into()),
            sort: SortKey::Title,
            descending: false,
        };
        fixture.state.generations.begin(Stream::Books, 1);
        let found = list(&fixture.state, &query, 1).unwrap().value.unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, fixture.epub);
        fixture.state.generations.begin(Stream::Books, 2);
        assert_eq!(list(&fixture.state, &query, 1).unwrap().value, None);
        let all = list(&fixture.state, &BookQuery::default(), 2).unwrap();
        assert_eq!(all.value.unwrap().len(), 2);
    }

    #[test]
    fn test_check_reports_missing_files() {
        let fixture = Fixture::new("library-check");
        assert_eq!(check(&fixture.state).unwrap(), FilesChecked::default());
        let path = fixture
            .state
            .library()
            .unwrap()
            .book(fixture.comic)
            .unwrap()
            .files[0]
            .path
            .clone();
        std::fs::remove_file(&path).unwrap();
        let checked = check(&fixture.state).unwrap();
        assert_eq!(
            checked.missing,
            [BookPath {
                book: fixture.comic,
                path
            }]
        );
    }

    #[test]
    fn test_plan_renames_follows_the_pattern() {
        let fixture = Fixture::new("library-renames");
        let plan = plan_renames(&fixture.state, &[fixture.epub], None).unwrap();
        assert_eq!(plan.referenced, 0);
        assert!(!plan.pattern.is_empty());
    }

    #[test]
    fn test_write_many_writes_epubs_and_skips_comics() {
        let fixture = Fixture::new("library-write");
        {
            let mut library = fixture.state.library().unwrap();
            let mut book = library.book(fixture.epub).unwrap();
            book.metadata.title = Some("Dune Messiah".into());
            library
                .set_metadata(fixture.epub, &book.metadata, FieldSet::EMPTY)
                .unwrap();
        }
        let reports = Mutex::new(Vec::new());
        let counts = write_many(
            &fixture.state,
            &[fixture.epub, fixture.comic, BookId(999)],
            &|count| reports.lock().unwrap().push(count),
        )
        .unwrap();
        assert_eq!(
            counts,
            WriteCounts {
                written: 1,
                skipped: 2,
                failed: 0
            }
        );
        let reports = reports.into_inner().unwrap();
        assert_eq!(reports.last(), Some(&Count { done: 3, total: 3 }));
        let path = write_one(&fixture.state, fixture.epub).unwrap();
        let record = exlibrust_core::open(&path).unwrap();
        assert_eq!(
            exlibrust_core::BookRecord::metadata(&record)
                .unwrap()
                .title
                .as_deref(),
            Some("Dune Messiah")
        );
        assert!(write_one(&fixture.state, fixture.comic).is_err());
    }
}
