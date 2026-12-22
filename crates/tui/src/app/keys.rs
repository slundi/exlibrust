//! Key handling, one method per [`Mode`].

use std::path::PathBuf;

use exlibrust_core::{
    BookFormat, BookId, ImportProgress, ImportStage, LibraryMode, RemoveFiles, config::expand_home,
};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{App, Mode, display_title, file_name, next_sort};
use crate::{
    completion,
    form::{EditForm, FormAction},
    input::Input,
    keymap::LibraryAction,
    worker::Request,
};

impl App {
    pub(super) fn on_browse_key(&mut self, key: KeyEvent) {
        match self.keymap.library.action(key) {
            Some(action) => self.on_library_action(action),
            // Esc is fixed: it clears the search first, then the marks, then
            // quits.
            None if key.code == KeyCode::Esc => {
                if self.query.search.is_some() {
                    self.query.search = None;
                    self.reload();
                } else if !self.marked.is_empty() {
                    self.marked.clear();
                    self.info("Marks cleared");
                } else {
                    self.should_quit = true;
                }
            }
            None => {}
        }
    }

    pub(super) fn on_library_action(&mut self, action: LibraryAction) {
        let page = isize::try_from(self.page()).unwrap_or(isize::MAX);
        match action {
            LibraryAction::Quit => self.should_quit = true,
            LibraryAction::Down => self.move_selection(1),
            LibraryAction::Up => self.move_selection(-1),
            LibraryAction::PageDown => self.move_selection(page),
            LibraryAction::PageUp => self.move_selection(-page),
            LibraryAction::First => self.select(0),
            LibraryAction::Last => self.select(self.books.len().saturating_sub(1)),
            LibraryAction::Search => {
                let current = self.query.search.clone().unwrap_or_default();
                self.mode = Mode::Search(Input::new(current));
            }
            LibraryAction::Sort => {
                self.query.sort = next_sort(self.query.sort);
                self.reload();
            }
            LibraryAction::Reverse => {
                self.query.descending = !self.query.descending;
                self.reload();
            }
            LibraryAction::Import if self.progress.is_some() => {
                self.error("An import is already running");
            }
            LibraryAction::Import => {
                self.mode = Mode::Import {
                    input: Input::default(),
                    candidates: Vec::new(),
                };
            }
            LibraryAction::Mark => self.toggle_mark(),
            LibraryAction::MarkAll => self.mark_all(),
            LibraryAction::Edit if !self.marked.is_empty() => self.open_bulk_form(),
            LibraryAction::Edit => match &self.detail {
                Some(book) if Some(book.id) == self.selected_id() => {
                    self.mode = Mode::Edit(Box::new(EditForm::new(book)));
                }
                _ => self.error("No book selected"),
            },
            LibraryAction::Remove => {
                if let Some(book) = self.selected_book() {
                    self.mode = Mode::ConfirmRemove {
                        id: book.id,
                        title: display_title(book).to_owned(),
                    };
                }
            }
            LibraryAction::CheckFiles => {
                self.info("Checking files…");
                self.requests.push(Request::CheckFiles);
            }
            LibraryAction::Reload => self.reload(),
            LibraryAction::Open => {
                if let Some(book) = self.selected_book() {
                    let text = format!("Opening {}…", display_title(book));
                    self.requests.push(Request::Open(book.id));
                    self.info(&text);
                }
            }
            LibraryAction::WriteMetadata if !self.marked.is_empty() => {
                self.confirm_write_marked();
            }
            LibraryAction::Rename => self.plan_rename(),
            LibraryAction::WriteMetadata => {
                match self.selected_id().map(|id| self.write_confirmation(id)) {
                    Some(Ok(mode)) => self.mode = mode,
                    Some(Err(message)) => self.error(message),
                    None => self.error("No book selected"),
                }
            }
            LibraryAction::Send => self.open_send_dialog(),
            LibraryAction::Devices => self.open_device_panel(),
            LibraryAction::Duplicates => self.open_duplicates(),
            LibraryAction::FetchMetadata => self.open_fetch(),
            LibraryAction::Help => self.mode = Mode::Help,
        }
    }

    pub(super) fn on_search_key(&mut self, mut input: Input, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.query.search = None;
                self.reload();
            }
            KeyCode::Enter => {}
            KeyCode::Down => {
                self.move_selection(1);
                self.mode = Mode::Search(input);
            }
            KeyCode::Up => {
                self.move_selection(-1);
                self.mode = Mode::Search(input);
            }
            _ => {
                if input.on_key(key) {
                    let text = input.value().trim();
                    self.query.search = (!text.is_empty()).then(|| text.to_owned());
                    self.reload();
                }
                self.mode = Mode::Search(input);
            }
        }
    }

    pub(super) fn on_import_key(
        &mut self,
        mut input: Input,
        mut candidates: Vec<String>,
        key: KeyEvent,
    ) {
        match key.code {
            KeyCode::Esc => return,
            KeyCode::Enter => {
                let path = input.value().trim();
                if path.is_empty() {
                    self.error("Type a file or folder to import");
                } else {
                    self.requests.push(Request::Import {
                        paths: vec![expand_home(path)],
                        in_place: self.import_in_place,
                    });
                    self.status = None;
                    self.progress = Some(ImportProgress {
                        stage: ImportStage::Scanning,
                        done: 0,
                        total: 0,
                    });
                    return;
                }
            }
            KeyCode::Char('r')
                if key.modifiers == KeyModifiers::CONTROL
                    && self.library_mode == LibraryMode::Managed =>
            {
                self.import_in_place = !self.import_in_place;
            }
            KeyCode::Tab => {
                let completion = completion::complete(input.value());
                input.set(completion.value);
                candidates = completion.candidates;
            }
            _ => {
                if input.on_key(key) {
                    candidates.clear();
                }
            }
        }
        self.mode = Mode::Import { input, candidates };
    }

    pub(super) fn on_edit_key(&mut self, mut form: Box<EditForm>, key: KeyEvent) {
        match form.on_key(key) {
            FormAction::Continue => self.mode = Mode::Edit(form),
            FormAction::Cancel => {}
            FormAction::Save { id, metadata, lock } => {
                self.info("Saving…");
                self.requests.push(Request::Save { id, metadata, lock });
            }
        }
    }

    pub(super) fn on_confirm_key(&mut self, id: BookId, title: String, key: KeyEvent) {
        let files = match key.code {
            KeyCode::Char('y') => RemoveFiles::Keep,
            KeyCode::Char('D') => RemoveFiles::Delete,
            KeyCode::Char('n') | KeyCode::Esc => return,
            _ => {
                self.mode = Mode::ConfirmRemove { id, title };
                return;
            }
        };
        self.info(&format!("Removing {title}…"));
        self.requests.push(Request::Remove { id, files });
    }
}

impl App {
    /// The confirmation popup for writing a book's metadata into its EPUB
    /// file, or why it cannot be written. Needs the loaded detail.
    pub(super) fn write_confirmation(&self, id: BookId) -> Result<Mode, &'static str> {
        let book = self
            .detail
            .as_ref()
            .filter(|book| book.id == id)
            .ok_or("The book is still loading")?;
        let file = book
            .files
            .iter()
            .find(|file| file.format == BookFormat::Epub)
            .ok_or("Only EPUB files can hold the metadata")?;
        if file.missing {
            return Err("The file of this book is missing");
        }
        Ok(Mode::ConfirmWrite {
            id,
            title: book
                .metadata
                .title
                .clone()
                .unwrap_or_else(|| "Untitled".to_owned()),
            path: file.path.clone(),
            managed: file.managed,
        })
    }

    pub(super) fn on_confirm_write_key(
        &mut self,
        id: BookId,
        title: String,
        path: PathBuf,
        managed: bool,
        key: KeyEvent,
    ) {
        match key.code {
            KeyCode::Char('y') | KeyCode::Enter => {
                self.info(&format!("Writing the metadata into {}…", file_name(&path)));
                self.requests.push(Request::WriteMetadata(id));
            }
            KeyCode::Char('n') | KeyCode::Esc => {}
            _ => {
                self.mode = Mode::ConfirmWrite {
                    id,
                    title,
                    path,
                    managed,
                };
            }
        }
    }
}
