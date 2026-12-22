//! Marked books and the actions on them: bulk edit, metadata written into
//! many files (the rename preview is in `rename`).

use std::collections::HashSet;

use exlibrust_core::{BookFormat, BookId};
use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent},
    layout::Rect,
    text::Line,
    widgets::Paragraph,
};

use super::{
    App, Mode, plural,
    popup::{line, open_popup, popup},
    view::{WRITE_KEYS, key_hints},
};
use crate::{
    bulk_form::{BulkAction, BulkForm},
    mouse::Hits,
    theme::Themed,
    worker::{Request, Response},
};

impl App {
    /// Marks or unmarks the selected book and moves down.
    pub(super) fn toggle_mark(&mut self) {
        let Some(id) = self.selected_id() else {
            return;
        };
        if !self.marked.remove(&id) {
            self.marked.insert(id);
        }
        self.move_selection(1);
    }

    /// Marks every book shown, or unmarks them if they all are.
    pub(super) fn mark_all(&mut self) {
        if self.books.iter().all(|book| self.marked.contains(&book.id)) {
            for book in &self.books {
                self.marked.remove(&book.id);
            }
        } else {
            self.marked.extend(self.books.iter().map(|book| book.id));
        }
    }

    /// Marked books: those shown in table order, then the hidden ones by id.
    pub(super) fn marked_ids(&self) -> Vec<BookId> {
        let mut ids: Vec<BookId> = self
            .books
            .iter()
            .map(|book| book.id)
            .filter(|id| self.marked.contains(id))
            .collect();
        let shown: HashSet<BookId> = self.books.iter().map(|book| book.id).collect();
        let mut hidden: Vec<BookId> = self
            .marked
            .iter()
            .copied()
            .filter(|id| !shown.contains(id))
            .collect();
        hidden.sort_unstable();
        ids.extend(hidden);
        ids
    }

    /// Books an action applies to: the marked ones, else the selected one.
    pub(super) fn targets(&self) -> Vec<BookId> {
        if self.marked.is_empty() {
            self.selected_id().into_iter().collect()
        } else {
            self.marked_ids()
        }
    }

    /// Loads the marked books to open the bulk edit form.
    pub(super) fn open_bulk_form(&mut self) {
        let ids = self.marked_ids();
        self.info(&format!(
            "Loading {} {}…",
            ids.len(),
            plural(ids.len(), "book")
        ));
        self.requests.push(Request::MarkedBooks(ids));
    }

    /// Asks before writing the metadata into the files of the marked books.
    pub(super) fn confirm_write_marked(&mut self) {
        if self.writing.is_some() {
            self.error("Metadata is already being written");
            return;
        }
        self.mode = Mode::ConfirmWriteMany {
            ids: self.marked_ids(),
        };
    }

    /// After a bulk edit, asks whether to write the new metadata into the
    /// files of the `changed` books, as a single edit does. Books listed
    /// with another format than EPUB are left out (books not shown, e.g.
    /// filtered out by a search, are kept: the writer skips them if needed);
    /// nothing is asked when none is left or a write is running.
    pub(super) fn offer_write_many(&mut self, changed: Vec<BookId>) {
        if self.writing.is_some() || !matches!(self.mode, Mode::Browse) {
            return;
        }
        let ids: Vec<BookId> = changed
            .into_iter()
            .filter(|id| {
                self.books
                    .iter()
                    .find(|book| book.id == *id)
                    .is_none_or(|book| book.format == Some(BookFormat::Epub))
            })
            .collect();
        if !ids.is_empty() {
            self.mode = Mode::ConfirmWriteMany { ids };
        }
    }

    pub(super) fn on_bulk_form_key(&mut self, mut form: Box<BulkForm>, key: KeyEvent) {
        match form.on_key(key) {
            BulkAction::Continue => self.mode = Mode::BulkEdit(form),
            BulkAction::Cancel => {}
            BulkAction::Save { edit, .. } if edit.is_empty() => self.info("Nothing to change"),
            BulkAction::Save { ids, edit } => {
                self.info(&format!(
                    "Saving {} {}…",
                    ids.len(),
                    plural(ids.len(), "book")
                ));
                self.requests.push(Request::BulkEdit { ids, edit });
            }
        }
    }

    pub(super) fn on_confirm_write_many_key(&mut self, ids: Vec<BookId>, key: KeyEvent) {
        match key.code {
            KeyCode::Char('y') | KeyCode::Enter => {
                self.status = None;
                self.writing = Some((0, ids.len()));
                self.requests.push(Request::WriteMetadataMany(ids));
            }
            KeyCode::Char('n') | KeyCode::Esc => {}
            _ => self.mode = Mode::ConfirmWriteMany { ids },
        }
    }

    /// Updates the state for an answer to a request on many books.
    pub(super) fn on_bulk_response(&mut self, response: Response) {
        match response {
            Response::MarkedBooks(books) => {
                if matches!(self.mode, Mode::Browse) && !books.is_empty() {
                    self.status = None;
                    self.mode = Mode::BulkEdit(Box::new(BulkForm::new(&books)));
                }
            }
            Response::BulkEdited {
                ids,
                changed,
                renamed,
            } => {
                let count = changed.len();
                let mut text = format!("Saved {count} {}", plural(count, "book"));
                if count < ids.len() {
                    text.push_str(&format!(" ({} unchanged)", ids.len() - count));
                }
                if renamed > 0 {
                    text.push_str(&format!(", {renamed} {} renamed", plural(renamed, "file")));
                }
                self.info(&text);
                self.refresh(&ids);
                self.offer_write_many(changed);
            }
            Response::RenamePlan(plan) => self.on_rename_plan(*plan),
            Response::Renamed(renames) => {
                let count = renames.len();
                self.info(&format!("Renamed {count} {}", plural(count, "file")));
                let ids: Vec<BookId> = renames.iter().map(|rename| rename.book).collect();
                self.refresh(&ids);
            }
            Response::WriteProgress { done, total } => {
                if self.writing.is_some() {
                    self.writing = Some((done, total));
                }
            }
            Response::MetadataWrittenMany {
                ids,
                written,
                skipped,
                failed,
            } => {
                self.writing = None;
                let mut text = format!(
                    "Metadata written into {written} {}",
                    plural(written, "file")
                );
                if skipped > 0 {
                    text.push_str(&format!(
                        ", {skipped} {} without an EPUB file skipped",
                        plural(skipped, "book")
                    ));
                }
                if failed > 0 {
                    text.push_str(&format!(", {failed} failed (see the log)"));
                }
                self.status = Some(super::Status {
                    text,
                    error: failed > 0,
                });
                self.refresh(&ids);
            }
            _ => {}
        }
    }

    /// Reloads the listing and the detail of the selected book if it is
    /// one of `ids`.
    fn refresh(&mut self, ids: &[BookId]) {
        self.reload();
        if let Some(id) = self.selected_id()
            && ids.contains(&id)
        {
            self.requests.push(Request::Book(id));
        }
    }

    pub(super) fn render_write_many(frame: &mut Frame, area: Rect, count: usize, hits: &Hits) {
        let width = area.width.saturating_sub(4).min(80);
        let inner = open_popup(frame, popup(area, width, 6), " Write metadata ");
        let text = vec![
            Line::from(format!(
                "Write the library metadata into the EPUB files of {count} {}?",
                plural(count, "book")
            )),
            Line::from("Books without an EPUB file on disk are skipped.".muted()),
            Line::from("Files outside the library (referenced) are changed too.".warning()),
            key_hints(WRITE_KEYS),
        ];
        hits.hints(line(inner, text.len() - 1), WRITE_KEYS);
        frame.render_widget(Paragraph::new(text), inner);
    }
}
