//! Background work: library queries, imports, edits and cover decoding run on
//! tokio's blocking pool and report back to the UI loop through a channel, so
//! the UI never waits on the disk.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result, anyhow};
use exlibrust_core::{
    Book, BookId, BookMetadata, BookQuery, BookSummary, FieldSet, ImportOptions, ImportProgress,
    Library, RemoveFiles,
};
use ratatui::crossterm::event::Event;
use ratatui_image::{
    picker::Picker,
    thread::{ResizeRequest, ResizeResponse, ThreadProtocol},
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// Everything the UI loop reacts to.
// Each message is moved once through the channel; boxing the large worker
// answers would cost an allocation per message for no measurable gain.
#[allow(clippy::large_enum_variant)]
pub enum Message {
    /// Terminal input (keys, resize).
    Terminal(Event),
    /// The terminal input stream broke: nothing more can be typed.
    InputClosed,
    /// Result of a background request.
    Worker(Response),
}

/// Work asked by the application.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// List books; `generation` lets the application drop stale answers.
    Books {
        /// Increasing request number.
        generation: u64,
        /// Search and sort.
        query: BookQuery,
    },
    /// Full record and cover of one book.
    Book(BookId),
    /// Import files and folders.
    Import(Vec<PathBuf>),
    /// Save edited metadata.
    Save {
        /// Edited book.
        id: BookId,
        /// New metadata.
        metadata: Box<BookMetadata>,
        /// Fields to lock.
        lock: FieldSet,
    },
    /// Remove a book.
    Remove {
        /// Book to remove.
        id: BookId,
        /// Whether its files are deleted too.
        files: RemoveFiles,
    },
    /// Refresh the missing-file flags.
    CheckFiles,
}

/// Answer to a [`Request`].
pub enum Response {
    /// Book list for the request with the same generation.
    Books {
        /// Generation of the request.
        generation: u64,
        /// Matching books, sorted.
        books: Vec<BookSummary>,
    },
    /// Full record and cover (if any) of a book.
    Book {
        /// The book.
        book: Box<Book>,
        /// Cover ready to be resized and drawn.
        cover: Option<ThreadProtocol>,
    },
    /// Import progress.
    Progress(ImportProgress),
    /// Import finished.
    Imported {
        /// Books added.
        added: usize,
        /// Files skipped as duplicates.
        duplicates: usize,
        /// Files that could not be imported (details in the log).
        failures: usize,
    },
    /// Import could not run at all.
    ImportFailed(String),
    /// Metadata saved.
    Saved(BookId),
    /// Book removed.
    Removed(BookId),
    /// Missing-file check done.
    Checked {
        /// Files currently missing.
        missing: usize,
        /// Files found again.
        restored: usize,
    },
    /// A cover was resized for its new area.
    Resized(ResizeResponse),
    /// A request failed.
    Failed(String),
}

/// Runs [`Request`]s in the background.
pub struct Worker {
    library: Arc<Mutex<Library>>,
    root: PathBuf,
    options: ImportOptions,
    picker: Arc<Picker>,
    resize: UnboundedSender<ResizeRequest>,
    messages: UnboundedSender<Message>,
}

impl Worker {
    /// Takes ownership of the library. Must be called inside a tokio
    /// runtime: it spawns the task resizing covers.
    pub fn new(
        library: Library,
        options: ImportOptions,
        picker: Picker,
        messages: UnboundedSender<Message>,
    ) -> Self {
        let (resize, requests) = unbounded_channel();
        tokio::spawn(resize_covers(requests, messages.clone()));
        Self {
            root: library.root().to_path_buf(),
            library: Arc::new(Mutex::new(library)),
            options,
            picker: Arc::new(picker),
            resize,
            messages,
        }
    }

    /// Starts `request` in the background; the answer arrives as a
    /// [`Message::Worker`].
    pub fn dispatch(&self, request: Request) {
        let messages = self.messages.clone();
        if let Request::Import(paths) = request {
            let root = self.root.clone();
            let options = self.options;
            tokio::task::spawn_blocking(move || {
                let response = import(&root, &paths, &options, &messages)
                    .unwrap_or_else(|error| Response::ImportFailed(format!("{error:#}")));
                send(&messages, response);
            });
            return;
        }
        let library = Arc::clone(&self.library);
        let picker = Arc::clone(&self.picker);
        let resize = self.resize.clone();
        tokio::task::spawn_blocking(move || {
            let response = run(&library, request, &picker, &resize).unwrap_or_else(|error| {
                log::error!("{error:#}");
                Response::Failed(format!("{error:#}"))
            });
            send(&messages, response);
        });
    }
}

/// Executes every request but imports, holding the library lock.
fn run(
    library: &Mutex<Library>,
    request: Request,
    picker: &Picker,
    resize: &UnboundedSender<ResizeRequest>,
) -> Result<Response> {
    let mut library = library
        .lock()
        .map_err(|_| anyhow!("the library is unusable after a crash in another task"))?;
    Ok(match request {
        Request::Books { generation, query } => Response::Books {
            generation,
            books: library.books(&query)?,
        },
        Request::Book(id) => {
            let book = library.book(id)?;
            let cover = library
                .cover_path(id)?
                .and_then(|path| match image::open(&path) {
                    Ok(image) => Some(ThreadProtocol::new(
                        resize.clone(),
                        Some(picker.new_resize_protocol(image)),
                    )),
                    Err(error) => {
                        log::warn!("cannot decode the cover {}: {error}", path.display());
                        None
                    }
                });
            Response::Book {
                book: Box::new(book),
                cover,
            }
        }
        Request::Save { id, metadata, lock } => {
            library.set_metadata(id, &metadata, lock)?;
            Response::Saved(id)
        }
        Request::Remove { id, files } => {
            library.remove(id, files)?;
            Response::Removed(id)
        }
        Request::CheckFiles => {
            let check = library.check_files()?;
            for (id, path) in &check.missing {
                log::warn!("book {id}: missing file {}", path.display());
            }
            Response::Checked {
                missing: check.missing.len(),
                restored: check.restored.len(),
            }
        }
        Request::Import(_) => return Err(anyhow!("imports run on their own connection")),
    })
}

/// Imports on a separate connection so the UI can keep browsing (SQLite WAL
/// allows readers during the import's writes).
fn import(
    root: &std::path::Path,
    paths: &[PathBuf],
    options: &ImportOptions,
    messages: &UnboundedSender<Message>,
) -> Result<Response> {
    let mut library = Library::open(root)
        .with_context(|| format!("cannot open the library {}", root.display()))?;
    log::info!("import of {paths:?} started");
    let report = library.import(paths, options, &|progress| {
        send(messages, Response::Progress(progress));
    })?;
    for duplicate in &report.duplicates {
        log::info!(
            "skipped {}: {:?} of book {}",
            duplicate.path.display(),
            duplicate.reason,
            duplicate.existing
        );
    }
    for failure in &report.failures {
        log::warn!(
            "cannot import {}: {}",
            failure.path.display(),
            failure.error
        );
    }
    log::info!(
        "import finished: {} added, {} duplicates, {} failures",
        report.added.len(),
        report.duplicates.len(),
        report.failures.len()
    );
    Ok(Response::Imported {
        added: report.added.len(),
        duplicates: report.duplicates.len(),
        failures: report.failures.len(),
    })
}

/// Resizes and encodes covers off the UI thread.
async fn resize_covers(
    mut requests: UnboundedReceiver<ResizeRequest>,
    messages: UnboundedSender<Message>,
) {
    while let Some(request) = requests.recv().await {
        let messages = messages.clone();
        tokio::task::spawn_blocking(move || match request.resize_encode() {
            Ok(resized) => send(&messages, Response::Resized(resized)),
            Err(error) => log::warn!("cannot draw the cover: {error}"),
        });
    }
}

fn send(messages: &UnboundedSender<Message>, response: Response) {
    if messages.send(Message::Worker(response)).is_err() {
        log::debug!("the UI has quit, dropping a background result");
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Write};

    use exlibrust_core::{LibraryMode, SortKey};
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "exlibrust-tui-worker-{name}-{}",
                std::process::id()
            ));
            if path.exists() {
                fs::remove_dir_all(&path).unwrap();
            }
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    /// A CBZ with one PNG page and a ComicInfo.xml.
    fn write_cbz(path: &std::path::Path, series: &str) {
        let mut page = Vec::new();
        image::RgbImage::from_pixel(30, 45, image::Rgb([200, 30, 30]))
            .write_to(
                &mut std::io::Cursor::new(&mut page),
                image::ImageFormat::Png,
            )
            .unwrap();
        let info = format!(
            "<ComicInfo><Series>{series}</Series><Number>1</Number><Writer>Someone</Writer></ComicInfo>"
        );
        let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for (name, content) in [
            ("01.png", page.as_slice()),
            ("ComicInfo.xml", info.as_bytes()),
        ] {
            zip.start_file(name, options).unwrap();
            zip.write_all(content).unwrap();
        }
        zip.finish().unwrap();
    }

    async fn next(receiver: &mut UnboundedReceiver<Message>) -> Response {
        loop {
            match receiver.recv().await.expect("worker channel open") {
                Message::Worker(Response::Progress(_)) => {}
                Message::Worker(response) => return response,
                Message::Terminal(_) | Message::InputClosed => panic!("unexpected input"),
            }
        }
    }

    fn worker(dir: &TempDir) -> (Worker, UnboundedReceiver<Message>) {
        let library = Library::create(&dir.0.join("library"), LibraryMode::Managed).unwrap();
        let (sender, receiver) = unbounded_channel();
        let worker = Worker::new(
            library,
            ImportOptions::default(),
            Picker::halfblocks(),
            sender,
        );
        (worker, receiver)
    }

    async fn books(worker: &Worker, receiver: &mut UnboundedReceiver<Message>) -> Vec<BookSummary> {
        worker.dispatch(Request::Books {
            generation: 3,
            query: BookQuery {
                sort: SortKey::Title,
                ..BookQuery::default()
            },
        });
        match next(receiver).await {
            Response::Books { generation, books } => {
                assert_eq!(generation, 3);
                books
            }
            _ => panic!("expected books"),
        }
    }

    #[tokio::test]
    async fn test_import_list_load_save_and_remove() {
        let dir = TempDir::new("flow");
        let sources = dir.0.join("sources");
        fs::create_dir_all(&sources).unwrap();
        write_cbz(&sources.join("saga.cbz"), "Saga");
        fs::write(sources.join("broken.cbz"), b"PK\x03\x04 not a zip").unwrap();
        let (worker, mut receiver) = worker(&dir);

        worker.dispatch(Request::Import(vec![sources]));
        let Response::Imported {
            added,
            duplicates,
            failures,
        } = next(&mut receiver).await
        else {
            panic!("expected an import report");
        };
        assert_eq!((added, duplicates, failures), (1, 0, 1));

        let listed = books(&worker, &mut receiver).await;
        assert_eq!(listed.len(), 1);
        let id = listed[0].id;

        worker.dispatch(Request::Book(id));
        let Response::Book { book, cover } = next(&mut receiver).await else {
            panic!("expected a book");
        };
        assert_eq!(book.metadata.series.as_deref(), Some("Saga"));
        assert!(cover.is_some(), "the cover thumbnail is decoded");

        let mut metadata = book.metadata.clone();
        metadata.title = Some("Saga, the first".into());
        worker.dispatch(Request::Save {
            id,
            metadata: Box::new(metadata),
            lock: FieldSet::TITLE,
        });
        assert!(matches!(next(&mut receiver).await, Response::Saved(saved) if saved == id));
        assert_eq!(
            books(&worker, &mut receiver).await[0].title.as_deref(),
            Some("Saga, the first")
        );

        worker.dispatch(Request::CheckFiles);
        assert!(matches!(
            next(&mut receiver).await,
            Response::Checked {
                missing: 0,
                restored: 0
            }
        ));

        worker.dispatch(Request::Remove {
            id,
            files: RemoveFiles::Delete,
        });
        assert!(matches!(next(&mut receiver).await, Response::Removed(removed) if removed == id));
        worker.dispatch(Request::Book(id));
        let Response::Failed(message) = next(&mut receiver).await else {
            panic!("expected a failure");
        };
        assert!(message.contains("no book with id"), "{message}");
    }

    // Windows cannot delete the database while the worker holds it open.
    #[cfg(unix)]
    #[tokio::test]
    async fn test_import_into_a_vanished_library_fails() {
        let dir = TempDir::new("vanished");
        let (worker, mut receiver) = worker(&dir);
        fs::remove_dir_all(dir.0.join("library/.exlibrust")).unwrap();
        worker.dispatch(Request::Import(vec![dir.0.clone()]));
        let Response::ImportFailed(message) = next(&mut receiver).await else {
            panic!("expected an import failure");
        };
        assert!(message.contains("cannot open the library"), "{message}");
    }

    #[test]
    fn test_import_request_is_rejected_by_run() {
        let dir = TempDir::new("run");
        let library = Library::create(&dir.0.join("library"), LibraryMode::Managed).unwrap();
        let (resize, _requests) = unbounded_channel();
        let result = run(
            &Mutex::new(library),
            Request::Import(Vec::new()),
            &Picker::halfblocks(),
            &resize,
        );
        assert!(result.is_err());
    }
}
