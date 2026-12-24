//! Book files given to the application (on the command line, by the file
//! manager through the file associations, or by a second launch that hands
//! them over before quitting): queued until the front-end watches them, then
//! looked up: a file already in the library (same content) opens in the
//! reader, any other goes to the import dialog.

use std::path::{Path, PathBuf};

use anyhow::Result;
use exlibrust_core::{BookFormat, BookId};
use serde::Serialize;
use tauri::{State, ipc::Channel};

use crate::{
    error::CommandError,
    state::{AppState, blocking, lock},
};

/// The catalogued book a file is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileBook {
    /// Its id.
    pub id: BookId,
    /// Format of its first file (the one the reader opens).
    pub format: Option<BookFormat>,
    /// Its title.
    pub title: Option<String>,
}

/// `paths` made absolute against `cwd` (a second launch's working folder).
pub fn absolute(paths: impl IntoIterator<Item = PathBuf>, cwd: &Path) -> Vec<PathBuf> {
    paths
        .into_iter()
        .map(|path| {
            if path.is_absolute() {
                path
            } else {
                cwd.join(path)
            }
        })
        .collect()
}

/// Sends `paths` to the front-end, or keeps them until it watches.
pub fn queue(state: &AppState, paths: Vec<PathBuf>) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    log::info!("files to open: {paths:?}");
    let mut opening = lock(&state.opening)?;
    match &opening.channel {
        Some(channel) => {
            if let Err(error) = channel.send(paths.clone()) {
                log::debug!("files not delivered, kept: {error}");
                opening.pending.extend(paths);
            }
        }
        None => opening.pending.extend(paths),
    }
    Ok(())
}

/// Makes `channel` the receiver of the files to open and sends it the ones
/// that arrived before.
pub fn watch(state: &AppState, channel: Channel<Vec<PathBuf>>) -> Result<()> {
    let mut opening = lock(&state.opening)?;
    let pending = std::mem::take(&mut opening.pending);
    if !pending.is_empty()
        && let Err(error) = channel.send(pending.clone())
    {
        log::debug!("files not delivered, kept: {error}");
        opening.pending = pending;
    }
    opening.channel = Some(channel);
    Ok(())
}

/// The catalogued book whose file has the content of `path`, if any.
pub fn book_of(state: &AppState, path: &Path) -> Result<Option<FileBook>> {
    let library = state.library()?;
    let check = library.existing_copies(&[path.to_path_buf()])?;
    let Some(copy) = check.copies.first() else {
        return Ok(None);
    };
    let book = library.book(copy.existing)?;
    Ok(Some(FileBook {
        id: book.id,
        format: book.files.first().map(|file| file.format),
        title: book.metadata.title,
    }))
}

/// Reports the files to open on `on_open` (those given at the start first).
#[tauri::command]
pub fn watch_open_files(
    state: State<'_, AppState>,
    on_open: Channel<Vec<PathBuf>>,
) -> Result<(), CommandError> {
    Ok(watch(&state, on_open)?)
}

/// The catalogued book a file is, or `None` (the file is to import).
#[tauri::command]
pub async fn file_book(
    state: State<'_, AppState>,
    path: PathBuf,
) -> Result<Option<FileBook>, CommandError> {
    let state = state.inner().clone();
    blocking(move || book_of(&state, &path)).await
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        sync::{Arc, Mutex},
    };

    use tauri::ipc::InvokeResponseBody;

    use super::*;
    use crate::test_support::Fixture;

    /// A channel recording what it receives.
    fn recorder() -> (Channel<Vec<PathBuf>>, Arc<Mutex<Vec<String>>>) {
        let received = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&received);
        let channel = Channel::new(move |body| {
            if let InvokeResponseBody::Json(json) = body {
                sink.lock().unwrap().push(json);
            }
            Ok(())
        });
        (channel, received)
    }

    #[test]
    fn test_files_wait_for_the_front_end_then_go_straight_to_it() {
        let fixture = Fixture::new("files-queue");
        queue(&fixture.state, Vec::new()).unwrap();
        queue(&fixture.state, vec!["/books/a.epub".into()]).unwrap();
        assert_eq!(fixture.state.opening.lock().unwrap().pending.len(), 1);
        let (channel, received) = recorder();
        watch(&fixture.state, channel).unwrap();
        assert!(fixture.state.opening.lock().unwrap().pending.is_empty());
        queue(&fixture.state, vec!["/books/b.cbz".into()]).unwrap();
        let received = received.lock().unwrap();
        assert_eq!(received.len(), 2);
        assert!(received[0].contains("a.epub") && received[1].contains("b.cbz"));
    }

    #[test]
    fn test_relative_paths_are_made_absolute() {
        let cwd = Path::new("/home/reader");
        assert_eq!(
            absolute(
                [PathBuf::from("a.epub"), PathBuf::from("/books/b.cbz")],
                cwd
            ),
            [PathBuf::from("/home/reader/a.epub"), "/books/b.cbz".into()]
        );
    }

    #[test]
    fn test_a_catalogued_file_is_found_by_its_content() {
        let fixture = Fixture::new("files-book");
        let library_file = fixture
            .state
            .library()
            .unwrap()
            .book(fixture.epub)
            .unwrap()
            .files[0]
            .path
            .clone();
        let copy = fixture.dir.join("elsewhere.epub");
        fs::copy(&library_file, &copy).unwrap();
        let found = book_of(&fixture.state, &copy).unwrap().unwrap();
        assert_eq!(found.id, fixture.epub);
        assert_eq!(found.format, Some(BookFormat::Epub));
        assert_eq!(found.title.as_deref(), Some("Dune"));

        let other = fixture.dir.join("other.epub");
        let mut data = fs::read(&library_file).unwrap();
        data.extend_from_slice(b"different");
        fs::write(&other, data).unwrap();
        assert_eq!(book_of(&fixture.state, &other).unwrap(), None);
    }
}
