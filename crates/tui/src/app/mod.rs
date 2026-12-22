//! Application state and updates (Elm architecture): key presses and worker
//! answers update the state and queue [`Request`]s for the worker; `view`
//! (in [`view`]) renders the state.

mod bulk;
mod detail_view;
mod devices;
mod devices_view;
mod duplicates;
pub(crate) mod duplicates_view;
mod fetch;
pub(crate) mod fetch_view;
mod keys;
mod mouse;
pub(crate) mod popup;
mod rename;
mod send_images;
mod sync;
mod synopsis;
pub(crate) mod view;

use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    fmt, mem,
    path::PathBuf,
    sync::Arc,
};

use exlibrust_core::{
    Book, BookId, BookQuery, BookSummary, DuplicateGroup, ImportProgress, LibraryMode,
    ReaderOptions, SendProgress, SortKey,
};
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui_image::thread::ThreadProtocol;

use crate::{
    bulk_form::BulkForm,
    form::EditForm,
    input::Input,
    keymap::Keymap,
    mouse::{Clicks, Hits},
    reader::{Outcome, Reader},
    worker::{Message, Request, Response, ScanStage},
};

/// Rows moved by Page Up / Page Down before the first render.
const DEFAULT_PAGE: usize = 10;

/// Whole TUI state.
#[derive(Debug, Default)]
pub struct App {
    should_quit: bool,
    /// Library location shown in the title.
    library: String,
    books: Vec<BookSummary>,
    selected: Option<usize>,
    query: BookQuery,
    /// Number of the latest book-list request; older answers are dropped.
    generation: u64,
    /// Full record of the selected book, once loaded.
    detail: Option<Book>,
    /// Cover of the selected book. Rendering resizes it, hence the cell.
    cover: RefCell<Option<Cover>>,
    mode: Mode,
    status: Option<Status>,
    /// Storage mode of the library: only a managed one offers to import
    /// files in place.
    library_mode: LibraryMode,
    /// The import dialog indexes files where they are instead of copying
    /// them (managed libraries; kept from one import to the next).
    import_in_place: bool,
    progress: Option<ImportProgress>,
    /// Progress of the running send to an e-reader.
    sending: Option<SendProgress>,
    /// Books marked for a bulk action.
    marked: HashSet<BookId>,
    /// Progress (done, total) of metadata written into many files.
    writing: Option<(usize, usize)>,
    /// Progress of the running duplicate scan (stage, done, total).
    scan: Option<(ScanStage, usize, usize)>,
    /// Progress (done, total) of the metadata fetch on marked books.
    fetching: Option<(usize, usize)>,
    /// Groups of the last scan, kept while the panel is closed.
    found: Option<Vec<DuplicateGroup>>,
    /// First visible row, kept between renders so scrolling is stable.
    offset: Cell<usize>,
    /// Visible rows, measured at render time.
    page: Cell<usize>,
    requests: Vec<Request>,
    /// Terminal size (columns, rows), for the reader layout.
    screen: (u16, u16),
    /// Reader settings from the configuration.
    reader_options: ReaderOptions,
    /// Key bindings from the configuration, shared with the readers.
    keymap: Arc<Keymap>,
    /// The terminal reports the mouse outside the reader (`[library] mouse`).
    mouse: bool,
    /// What the last render drew where, for clicks.
    hits: Hits,
    /// The last click, to tell double clicks.
    clicks: Clicks,
}

/// What has the keyboard.
#[derive(Debug, Default)]
enum Mode {
    /// Book table.
    #[default]
    Browse,
    /// Typing a search; the table filters as you type.
    Search(Input),
    /// Import dialog: path input with completion.
    Import {
        input: Input,
        candidates: Vec<String>,
    },
    /// Metadata edit form.
    Edit(Box<EditForm>),
    /// Remove confirmation.
    ConfirmRemove { id: BookId, title: String },
    /// Confirmation before writing the metadata into the EPUB file.
    ConfirmWrite {
        id: BookId,
        title: String,
        path: PathBuf,
        /// The file belongs to the library (managed mode).
        managed: bool,
    },
    /// Edit form of the marked books.
    BulkEdit(Box<BulkForm>),
    /// Confirmation before writing the metadata into many files.
    ConfirmWriteMany { ids: Vec<BookId> },
    /// Rename preview.
    Rename(Box<rename::RenameDialog>),
    /// Groups of duplicates.
    Duplicates(Box<duplicates::DuplicatePanel>),
    /// Candidates of the online providers for one book.
    Fetch(Box<fetch::FetchPanel>),
    /// Confirmation before fetching metadata for the marked books.
    ConfirmFetchMany { ids: Vec<BookId> },
    /// Key help.
    Help,
    /// Send dialog: reader, options, size estimate.
    Send(Box<devices::SendDialog>),
    /// Books on the connected readers.
    Devices(Box<devices::DevicePanel>),
    /// A book open in the reader.
    Reader(Box<Reader>),
}

/// Message shown in the status line.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Status {
    text: String,
    error: bool,
}

/// Cover being displayed, with the book it belongs to.
struct Cover {
    id: BookId,
    protocol: ThreadProtocol,
}

impl fmt::Debug for Cover {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Cover")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl App {
    /// State for the library at `library` (shown in the title); queues the
    /// first book listing.
    pub fn new(library: String) -> Self {
        let mut app = Self {
            library,
            ..Self::default()
        };
        app.reload();
        app
    }

    /// Sets the storage mode of the opened library (managed by default).
    pub fn set_library_mode(&mut self, mode: LibraryMode) {
        self.library_mode = mode;
    }

    /// Sets the reader settings (from the configuration).
    pub fn set_reader_options(&mut self, options: ReaderOptions) {
        self.reader_options = options;
    }

    /// Turns the mouse on or off outside the reader (`[library] mouse`).
    pub fn set_mouse(&mut self, on: bool) {
        self.mouse = on;
    }

    /// Sets the key bindings (from the configuration).
    pub fn set_keymap(&mut self, keymap: Keymap) {
        self.keymap = Arc::new(keymap);
    }

    /// Records the terminal size; the reader re-flows to it.
    pub fn resize(&mut self, columns: u16, rows: u16) {
        self.screen = (columns, rows);
        if let Mode::Reader(reader) = &mut self.mode {
            reader.resize(self.screen);
        }
    }

    /// `true` once the user asked to leave.
    pub fn should_quit(&self) -> bool {
        self.should_quit
    }

    /// `true` while the terminal should report the mouse: in the library
    /// with `[library] mouse` on, in the EPUB reader with `[reader] mouse`
    /// on. Otherwise the terminal keeps its own text selection.
    pub fn wants_mouse(&self) -> bool {
        match &self.mode {
            Mode::Reader(reader) => self.reader_options.mouse && reader.wants_mouse(),
            _ => self.mouse,
        }
    }

    /// Takes the requests queued for the worker.
    pub fn take_requests(&mut self) -> Vec<Request> {
        mem::take(&mut self.requests)
    }

    /// Updates the state for a terminal event or a worker answer.
    pub fn on_message(&mut self, message: Message) {
        match message {
            Message::Terminal(Event::Key(key)) if key.kind != KeyEventKind::Release => {
                self.on_key_event(key);
            }
            Message::Terminal(Event::Resize(columns, rows)) => self.resize(columns, rows),
            Message::Terminal(Event::Mouse(mouse)) => {
                if let Mode::Reader(reader) = &mut self.mode {
                    reader.on_mouse(mouse);
                    self.requests.extend(reader.take_requests());
                } else {
                    self.on_mouse(mouse);
                }
            }
            Message::Terminal(_) => {}
            Message::InputClosed => self.quit(),
            Message::Worker(response) => self.on_response(response),
        }
    }

    /// Updates the state for a pressed key without modifiers.
    #[cfg(test)]
    pub fn on_key(&mut self, code: KeyCode) {
        self.on_key_event(KeyEvent::from(code));
    }

    /// Updates the state for a pressed key.
    pub fn on_key_event(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.quit();
            return;
        }
        match mem::take(&mut self.mode) {
            Mode::Browse => self.on_browse_key(key),
            Mode::Search(input) => self.on_search_key(input, key),
            Mode::Import { input, candidates } => self.on_import_key(input, candidates, key),
            Mode::Edit(form) => self.on_edit_key(form, key),
            Mode::ConfirmRemove { id, title } => self.on_confirm_key(id, title, key),
            Mode::ConfirmWrite {
                id,
                title,
                path,
                managed,
            } => self.on_confirm_write_key(id, title, path, managed, key),
            Mode::BulkEdit(form) => self.on_bulk_form_key(form, key),
            Mode::ConfirmWriteMany { ids } => self.on_confirm_write_many_key(ids, key),
            Mode::Rename(dialog) => self.on_rename_key(dialog, key),
            Mode::Duplicates(panel) => self.on_duplicates_key(panel, key),
            Mode::Fetch(panel) => self.on_fetch_key(panel, key),
            Mode::ConfirmFetchMany { ids } => self.on_confirm_fetch_many_key(ids, key),
            Mode::Help => {}
            Mode::Send(dialog) => self.on_send_key(dialog, key),
            Mode::Devices(panel) => self.on_devices_key(panel, key),
            Mode::Reader(mut reader) => {
                let outcome = reader.on_key(key);
                self.requests.extend(reader.take_requests());
                if outcome == Outcome::Stay {
                    self.mode = Mode::Reader(reader);
                }
            }
        }
    }

    /// Leaves the program, saving the reading position first.
    fn quit(&mut self) {
        if let Mode::Reader(reader) = &self.mode {
            self.requests.push(reader.save_request());
        }
        self.should_quit = true;
    }

    /// Updates the state for a worker answer.
    pub fn on_response(&mut self, response: Response) {
        let response = match &mut self.mode {
            Mode::Reader(reader) => {
                let unhandled = reader.on_response(response);
                self.requests.extend(reader.take_requests());
                match unhandled {
                    Some(Response::Failed(message)) => {
                        log::warn!("{message}");
                        reader.error(&message);
                        return;
                    }
                    Some(response) => response,
                    None => return,
                }
            }
            _ => response,
        };
        match response {
            Response::Books { generation, books } if generation == self.generation => {
                self.set_books(books);
            }
            Response::Books { .. } => {}
            Response::Book { book, cover } => {
                if Some(book.id) == self.selected_id() {
                    *self.cover.get_mut() = cover.map(|protocol| Cover {
                        id: book.id,
                        protocol,
                    });
                    self.detail = Some(*book);
                }
            }
            Response::Progress(progress) => self.progress = Some(progress),
            Response::Imported {
                added,
                duplicates,
                failures,
            } => {
                self.progress = None;
                let mut text = format!("Imported {added} {}", plural(added, "book"));
                if duplicates > 0 {
                    text.push_str(&format!(
                        ", skipped {duplicates} {}",
                        plural(duplicates, "duplicate")
                    ));
                }
                if failures > 0 {
                    text.push_str(&format!(
                        ", {failures} {} (see the log)",
                        plural(failures, "failure")
                    ));
                }
                self.status = Some(Status {
                    text,
                    error: failures > 0,
                });
                self.reload();
            }
            Response::ImportFailed(message) => {
                self.progress = None;
                self.error(&format!("Import failed: {message}"));
            }
            Response::Saved(id) => {
                self.info("Saved");
                self.reload();
                if self.selected_id() == Some(id) {
                    self.requests.push(Request::Book(id));
                }
                if matches!(self.mode, Mode::Browse)
                    && let Ok(mode) = self.write_confirmation(id)
                {
                    self.mode = mode;
                }
            }
            Response::MetadataWritten { id, path } => {
                self.info(&format!("Metadata written into {}", file_name(&path)));
                if self.selected_id() == Some(id) {
                    self.requests.push(Request::Book(id));
                }
            }
            Response::Removed(id) => {
                self.info("Removed");
                self.marked.remove(&id);
                if self.detail.as_ref().is_some_and(|book| book.id == id) {
                    self.detail = None;
                    *self.cover.get_mut() = None;
                }
                self.reload();
            }
            Response::Synced(counts) => self.on_synced(counts),
            Response::Checked { missing, restored } => {
                let text = format!(
                    "{missing} missing {}, {restored} found again",
                    plural(missing, "file")
                );
                self.status = Some(Status {
                    text,
                    error: missing > 0,
                });
                self.reload();
            }
            Response::Resized(resized) => {
                if let Some(cover) = self.cover.get_mut() {
                    cover.protocol.update_resized_protocol(resized);
                }
            }
            Response::Opened(opened) => {
                if matches!(self.mode, Mode::Browse | Mode::Search(_)) {
                    self.status = None;
                    let mut reader = Reader::new(*opened, self.screen, self.reader_options)
                        .with_keymap(Arc::clone(&self.keymap));
                    self.requests.extend(reader.take_requests());
                    self.mode = Mode::Reader(Box::new(reader));
                }
            }
            // Late answers for a closed reader.
            Response::Chapter { .. }
            | Response::EpubImage { .. }
            | Response::SearchResults { .. }
            | Response::PageView { .. }
            | Response::Thumbnail { .. }
            | Response::Bookmarks { .. } => {}
            response @ (Response::Devices(_)
            | Response::Estimate { .. }
            | Response::BookImages { .. }
            | Response::ImageThumbnail { .. }
            | Response::SendProgress(_)
            | Response::Sent { .. }
            | Response::SendFailed(_)
            | Response::DeviceBooks { .. }) => self.on_device_response(response),
            response @ (Response::MarkedBooks(_)
            | Response::BulkEdited { .. }
            | Response::RenamePlan(_)
            | Response::Renamed(_)
            | Response::WriteProgress { .. }
            | Response::MetadataWrittenMany { .. }) => self.on_bulk_response(response),
            response @ (Response::ScanProgress { .. }
            | Response::Duplicates(_)
            | Response::ScanFailed(_)
            | Response::MergePlan(_)
            | Response::Merged(_)
            | Response::Dismissed(_)) => self.on_duplicates_response(response),
            response @ (Response::Candidates(_)
            | Response::FetchFailed { .. }
            | Response::CandidateCover { .. }
            | Response::MatchApplied { .. }
            | Response::FetchProgress { .. }
            | Response::FetchedMany(_)
            | Response::CoverApplied { .. }) => self.on_fetch_response(response),
            Response::Failed(message) => {
                if let Mode::Rename(dialog) = &mut self.mode {
                    dialog.failed();
                }
                self.error(&message);
            }
        }
    }

    /// Replaces the listing, keeping the selected book when it is still
    /// there, and loads the selected book if it changed.
    fn set_books(&mut self, books: Vec<BookSummary>) {
        let previous = self.selected_id();
        let previous_index = self.selected.unwrap_or(0);
        if self.query.search.is_none() && !self.marked.is_empty() {
            // The whole library: forget marks of books removed meanwhile.
            let listed: HashSet<BookId> = books.iter().map(|book| book.id).collect();
            self.marked.retain(|id| listed.contains(id));
        }
        self.books = books;
        self.selected = previous
            .and_then(|id| self.books.iter().position(|book| book.id == id))
            .or_else(|| (!self.books.is_empty()).then(|| previous_index.min(self.books.len() - 1)));
        if self.selected_id() != previous {
            self.selection_changed();
        }
    }

    fn move_selection(&mut self, delta: isize) {
        let current = self.selected.unwrap_or(0);
        self.select(current.saturating_add_signed(delta));
    }

    fn select(&mut self, index: usize) {
        if self.books.is_empty() {
            return;
        }
        let index = index.min(self.books.len() - 1);
        if self.selected != Some(index) {
            self.selected = Some(index);
            self.selection_changed();
        }
    }

    fn selection_changed(&mut self) {
        self.detail = None;
        *self.cover.get_mut() = None;
        if let Some(id) = self.selected_id() {
            self.requests.push(Request::Book(id));
        }
    }

    fn selected_book(&self) -> Option<&BookSummary> {
        self.selected.and_then(|index| self.books.get(index))
    }

    fn selected_id(&self) -> Option<BookId> {
        self.selected_book().map(|book| book.id)
    }

    fn page(&self) -> usize {
        match self.page.get() {
            0 => DEFAULT_PAGE,
            rows => rows,
        }
    }

    fn reload(&mut self) {
        self.generation += 1;
        self.requests.push(Request::Books {
            generation: self.generation,
            query: self.query.clone(),
        });
    }

    fn info(&mut self, text: &str) {
        self.status = Some(Status {
            text: text.to_owned(),
            error: false,
        });
    }

    fn error(&mut self, text: &str) {
        self.status = Some(Status {
            text: text.to_owned(),
            error: true,
        });
    }
}

fn next_sort(sort: SortKey) -> SortKey {
    match sort {
        SortKey::Title => SortKey::Author,
        SortKey::Author => SortKey::Series,
        SortKey::Series => SortKey::Added,
        SortKey::Added => SortKey::Title,
    }
}

fn display_title(book: &BookSummary) -> &str {
    book.title.as_deref().unwrap_or("Untitled")
}

/// The last component of `path`, for messages.
fn file_name(path: &std::path::Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

pub(crate) fn plural(count: usize, word: &str) -> String {
    if count == 1 {
        word.to_owned()
    } else {
        format!("{word}s")
    }
}

#[cfg(test)]
mod tests {
    use ratatui::{Terminal, backend::TestBackend};

    use super::*;

    fn render(app: &App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(60, 8)).unwrap();
        terminal.draw(|frame| app.view(frame)).unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }

    #[test]
    fn test_quit_keys_set_should_quit() {
        for code in [KeyCode::Char('q'), KeyCode::Esc] {
            let mut app = App::default();
            app.on_key(code);
            assert!(app.should_quit(), "{code:?}");
        }
    }

    #[test]
    fn test_other_keys_are_ignored() {
        let mut app = App::default();
        app.on_key(KeyCode::Char('x'));
        app.on_key(KeyCode::Enter);
        assert!(!app.should_quit());
    }

    #[test]
    fn test_view_shows_title_formats_and_help() {
        let screen = render(&App::default());
        assert!(screen.contains("exlibrust"));
        assert!(screen.contains("Your library is empty."));
        assert!(screen.contains("epub, cbz, cbr, cb7"));
        assert!(screen.contains("quit"));
    }
}

#[cfg(test)]
mod bulk_tests;
#[cfg(test)]
mod devices_free_tests;
#[cfg(test)]
mod devices_tests;
#[cfg(test)]
mod duplicates_tests;
#[cfg(test)]
mod fetch_cover_tests;
#[cfg(test)]
mod fetch_tests;
#[cfg(test)]
mod keymap_tests;
#[cfg(test)]
mod mouse_tests;
#[cfg(test)]
mod reader_tests;
#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod update_tests;
#[cfg(test)]
mod write_tests;
