//! Background work: library queries, imports, edits, cover decoding and the
//! reader's book access run on tokio's blocking pool and report back to the UI
//! loop through a channel, so the UI never waits on the disk.

mod pages;
mod session;

use std::{
    collections::HashMap,
    fmt,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result, anyhow};
use exlibrust_core::{
    Book, BookId, BookMetadata, BookQuery, BookSummary, Bookmark, BookmarkId, Chapter, Document,
    FieldSet, ImportOptions, ImportProgress, Library, Position, Progress, RemoveFiles, SearchHit,
    TocEntry,
};
pub use pages::{Fit, PageView};
use ratatui::crossterm::event::Event;
use ratatui_image::{
    picker::Picker,
    protocol::Protocol,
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
    /// Open a book in the reader (it becomes the session).
    Open(BookId),
    /// Read a chapter of the open EPUB.
    Chapter(usize),
    /// Decode an image of the open EPUB for `size` cells (columns, rows).
    EpubImage {
        /// Root-relative location in the EPUB.
        href: String,
        /// Space reserved by the layout.
        size: (u16, u16),
    },
    /// Search the open EPUB.
    Search(String),
    /// Draw pages of the open comic.
    PageView(PageView),
    /// Draw thumbnails of comic pages, each fitting `size` cells.
    Thumbnails {
        /// Page indexes.
        pages: Vec<usize>,
        /// Thumbnail size (columns, rows).
        size: (u16, u16),
    },
    /// Save the reading position.
    SaveProgress {
        /// Book being read.
        id: BookId,
        /// Current place.
        position: Position,
        /// Estimated part read.
        fraction: f32,
    },
    /// Add a bookmark.
    AddBookmark {
        /// Book being read.
        id: BookId,
        /// Bookmarked place.
        position: Position,
        /// Label shown in the list.
        label: String,
    },
    /// Remove a bookmark.
    RemoveBookmark {
        /// Book being read.
        id: BookId,
        /// Bookmark to remove.
        bookmark: BookmarkId,
    },
    /// Close the reader: save the position and drop the session.
    Close {
        /// Book being read.
        id: BookId,
        /// Last place.
        position: Position,
        /// Estimated part read.
        fraction: f32,
    },
}

/// An image encoded for the terminal, ready to draw at a fixed size.
pub struct Picture(pub Protocol);

impl fmt::Debug for Picture {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let size = self.0.size();
        write!(formatter, "Picture({}x{})", size.width, size.height)
    }
}

/// A book opened for reading.
#[derive(Debug)]
pub struct OpenedBook {
    /// Book identifier.
    pub id: BookId,
    /// Title shown in the reader.
    pub title: String,
    /// Format-specific content.
    pub content: OpenedContent,
    /// Saved reading position.
    pub progress: Option<Progress>,
    /// Bookmarks, in reading order.
    pub bookmarks: Vec<Bookmark>,
    /// Terminal cell size in pixels (width, height), to size images.
    pub font_size: (u16, u16),
}

/// What the reader needs to know about the opened book.
#[derive(Debug)]
pub enum OpenedContent {
    /// Reflowable book.
    Epub {
        /// Reading order.
        chapters: Vec<Chapter>,
        /// Table of contents.
        toc: Vec<TocEntry>,
    },
    /// Comic or manga.
    Comic {
        /// Number of pages.
        pages: usize,
        /// Manga order.
        right_to_left: bool,
    },
}

/// A chapter ready for layout.
#[derive(Debug)]
pub struct LoadedChapter {
    /// Content.
    pub document: Document,
    /// Pixel size (width, height) of each decodable image, by href.
    pub image_sizes: HashMap<String, (u32, u32)>,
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
    /// A book was opened for reading.
    Opened(Box<OpenedBook>),
    /// A chapter of the open EPUB.
    Chapter {
        /// Open book.
        book: BookId,
        /// Chapter index.
        index: usize,
        /// Its content.
        chapter: Box<LoadedChapter>,
    },
    /// An image of the open EPUB (`None` if it cannot be decoded).
    EpubImage {
        /// Open book.
        book: BookId,
        /// Requested image.
        href: String,
        /// Requested size.
        size: (u16, u16),
        /// Encoded image.
        picture: Option<Picture>,
    },
    /// Search results in the open EPUB.
    SearchResults {
        /// Open book.
        book: BookId,
        /// Searched text.
        query: String,
        /// Matches, in reading order.
        hits: Vec<SearchHit>,
    },
    /// Drawn comic pages (`picture` is `None` if a page cannot be decoded).
    PageView {
        /// Open book.
        book: BookId,
        /// Generation of the request.
        generation: u64,
        /// Pages drawn (a landscape page is drawn alone).
        shown: Vec<usize>,
        /// Encoded view.
        picture: Option<Picture>,
        /// Pan increment on each axis, 0 when the view does not overflow.
        pan_step: (f32, f32),
    },
    /// A comic page thumbnail.
    Thumbnail {
        /// Open book.
        book: BookId,
        /// Page index.
        page: usize,
        /// Encoded thumbnail.
        picture: Option<Picture>,
    },
    /// Bookmarks after a change.
    Bookmarks {
        /// Book.
        book: BookId,
        /// All its bookmarks, in reading order.
        bookmarks: Vec<Bookmark>,
    },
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
    session: session::Shared,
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
            session: session::Shared::default(),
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
        if session::is_reader_request(&request) {
            let library = Arc::clone(&self.library);
            let shared = Arc::clone(&self.session);
            let picker = Arc::clone(&self.picker);
            let limits = self.options.limits;
            tokio::task::spawn_blocking(move || {
                let resources = session::Resources {
                    library: &library,
                    session: &shared,
                    picker: &picker,
                    limits,
                    messages: &messages,
                };
                if let Err(error) = session::handle(&resources, request) {
                    log::error!("{error:#}");
                    send(&messages, Response::Failed(format!("{error:#}")));
                }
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
        other => return Err(anyhow!("reader request without a session: {other:?}")),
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
mod tests;

#[cfg(test)]
mod session_tests;
