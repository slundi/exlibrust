//! Book readers: EPUB (re-flowed text) and comics (page images).
//!
//! Like [`App`](crate::app::App), readers are pure state: keys and worker
//! answers update them and queue [`Request`]s, collected by the application
//! with [`Reader::take_requests`].

mod comic;
mod epub;
mod epub_keys;
mod layout;
mod links;
mod view;
pub(crate) mod wrap;

use std::{mem, sync::Arc};

use exlibrust_core::{BookId, Bookmark, ReaderOptions};
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent};

pub use self::{comic::ComicReader, epub::EpubReader};
use crate::{
    input::Input,
    keymap::Keymap,
    worker::{OpenedBook, OpenedContent, Request, Response},
};

/// Terminal size used before the first resize event.
const FALLBACK_SCREEN: (u16, u16) = (80, 24);

/// What the application does after a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Keep reading.
    Stay,
    /// Back to the library (the close request is already queued).
    Close,
}

/// An open book.
#[derive(Debug)]
pub enum Reader {
    /// Reflowable book.
    Epub(Box<EpubReader>),
    /// Comic or manga.
    Comic(Box<ComicReader>),
}

/// Popup over the page.
#[derive(Debug, Default)]
enum Overlay {
    #[default]
    None,
    /// Table of contents (EPUB).
    Toc { selected: usize },
    /// Search text being typed (EPUB).
    SearchInput(Input),
    /// Search results (EPUB).
    SearchResults { selected: usize },
    /// Page number being typed (comics).
    GoTo(Input),
    /// Bookmark list.
    Bookmarks { selected: usize },
    /// Links on screen (EPUB).
    Links {
        links: Vec<links::LinkChoice>,
        selected: usize,
    },
    /// What to do with a link (EPUB).
    Link {
        choice: links::LinkChoice,
        selected: usize,
    },
    /// Key help.
    Help,
}

/// State shared by both readers.
#[derive(Debug)]
struct Common {
    id: BookId,
    title: String,
    bookmarks: Vec<Bookmark>,
    status: Option<(String, bool)>,
    overlay: Overlay,
    screen: (u16, u16),
    requests: Vec<Request>,
    keymap: Arc<Keymap>,
}

impl Common {
    fn new(opened: &OpenedBook, screen: (u16, u16)) -> Self {
        Self {
            id: opened.id,
            title: opened.title.clone(),
            bookmarks: opened.bookmarks.clone(),
            status: None,
            overlay: Overlay::None,
            screen: if screen.0 == 0 || screen.1 == 0 {
                FALLBACK_SCREEN
            } else {
                screen
            },
            requests: Vec::new(),
            keymap: Arc::default(),
        }
    }

    fn info(&mut self, text: impl Into<String>) {
        self.status = Some((text.into(), false));
    }

    fn error(&mut self, text: impl Into<String>) {
        self.status = Some((text.into(), true));
    }

    /// Keys of the bookmark list; returns the bookmark to jump to.
    fn on_bookmarks_key(&mut self, mut selected: usize, key: KeyEvent) -> Option<Bookmark> {
        let count = self.bookmarks.len();
        match key.code {
            KeyCode::Esc | KeyCode::Char('q' | 'b') => return None,
            KeyCode::Enter => return self.bookmarks.get(selected).cloned(),
            KeyCode::Char('d') | KeyCode::Delete => {
                if let Some(bookmark) = self.bookmarks.get(selected) {
                    self.requests.push(Request::RemoveBookmark {
                        id: self.id,
                        bookmark: bookmark.id,
                    });
                    self.bookmarks.remove(selected);
                    self.info("Bookmark removed");
                }
            }
            _ => selected = move_in_list(selected, count, key.code),
        }
        self.overlay = Overlay::Bookmarks {
            selected: selected.min(count.saturating_sub(1)),
        };
        None
    }

    /// Opens the bookmark list, or says how to add one (`hint`: the key of
    /// the "add bookmark" action, if bound).
    fn open_bookmarks(&mut self, hint: Option<String>) {
        if !self.bookmarks.is_empty() {
            self.overlay = Overlay::Bookmarks { selected: 0 };
            return;
        }
        match hint {
            Some(key) => self.error(format!("No bookmarks: press {key} to add one")),
            None => self.error("No bookmarks yet"),
        }
    }

    fn add_bookmark(&mut self, position: exlibrust_core::Position, label: String) {
        self.requests.push(Request::AddBookmark {
            id: self.id,
            position,
            label,
        });
        self.info("Bookmark added");
    }
}

/// New selection in a list of `count` items after a movement key.
fn move_in_list(selected: usize, count: usize, code: KeyCode) -> usize {
    let last = count.saturating_sub(1);
    match code {
        KeyCode::Char('j') | KeyCode::Down => (selected + 1).min(last),
        KeyCode::Char('k') | KeyCode::Up => selected.saturating_sub(1),
        KeyCode::PageDown => (selected + 10).min(last),
        KeyCode::PageUp => selected.saturating_sub(10),
        KeyCode::Char('g') | KeyCode::Home => 0,
        KeyCode::Char('G') | KeyCode::End => last,
        _ => selected,
    }
}

impl Reader {
    /// Reader for an opened book, at its saved position; queues the first
    /// chapter or page.
    pub fn new(opened: OpenedBook, screen: (u16, u16), options: ReaderOptions) -> Self {
        match &opened.content {
            OpenedContent::Epub { .. } => {
                Self::Epub(Box::new(EpubReader::new(opened, screen, options)))
            }
            OpenedContent::Comic { .. } => Self::Comic(Box::new(ComicReader::new(opened, screen))),
        }
    }

    /// Uses `keymap` instead of the default keys.
    #[must_use]
    pub fn with_keymap(mut self, keymap: Arc<Keymap>) -> Self {
        self.common_mut().keymap = keymap;
        self
    }

    /// The open book.
    pub fn id(&self) -> BookId {
        self.common().id
    }

    fn common(&self) -> &Common {
        match self {
            Self::Epub(reader) => &reader.common,
            Self::Comic(reader) => &reader.common,
        }
    }

    fn common_mut(&mut self) -> &mut Common {
        match self {
            Self::Epub(reader) => &mut reader.common,
            Self::Comic(reader) => &mut reader.common,
        }
    }

    /// Takes the requests queued for the worker.
    pub fn take_requests(&mut self) -> Vec<Request> {
        mem::take(&mut self.common_mut().requests)
    }

    /// Handles a key.
    pub fn on_key(&mut self, key: KeyEvent) -> Outcome {
        match self {
            Self::Epub(reader) => reader.on_key(key),
            Self::Comic(reader) => reader.on_key(key),
        }
    }

    /// Handles a mouse event (EPUB: link clicks and the wheel).
    pub fn on_mouse(&mut self, mouse: MouseEvent) {
        if let Self::Epub(reader) = self {
            reader.on_mouse(mouse);
        }
    }

    /// `true` when the reader uses the mouse (the EPUB reader).
    pub fn wants_mouse(&self) -> bool {
        matches!(self, Self::Epub(_))
    }

    /// Handles a worker answer about the open book. Returns it back when it
    /// is not a reader answer.
    pub fn on_response(&mut self, response: Response) -> Option<Response> {
        if let Response::Bookmarks { book, bookmarks } = response {
            if book == self.id() {
                self.common_mut().bookmarks = bookmarks;
            }
            return None;
        }
        match self {
            Self::Epub(reader) => reader.on_response(response),
            Self::Comic(reader) => reader.on_response(response),
        }
    }

    /// The terminal was resized.
    pub fn resize(&mut self, screen: (u16, u16)) {
        match self {
            Self::Epub(reader) => reader.resize(screen),
            Self::Comic(reader) => reader.resize(screen),
        }
    }

    /// Shows an error in the status line.
    pub fn error(&mut self, message: &str) {
        self.common_mut().error(message);
    }

    /// Request saving the current position (when quitting).
    pub fn save_request(&self) -> Request {
        let (position, fraction) = self.position();
        Request::SaveProgress {
            id: self.id(),
            position,
            fraction,
        }
    }

    fn position(&self) -> (exlibrust_core::Position, f32) {
        match self {
            Self::Epub(reader) => reader.position(),
            Self::Comic(reader) => reader.position(),
        }
    }
}

/// Queues the request closing the reader.
fn close(common: &mut Common, position: exlibrust_core::Position, fraction: f32) -> Outcome {
    common.requests.push(Request::Close {
        id: common.id,
        position,
        fraction,
    });
    Outcome::Close
}

#[cfg(test)]
mod tests;
