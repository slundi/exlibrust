//! EPUB reader keys: page turns, chapters, table of contents, search,
//! bookmarks and text width.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{
    Outcome, Overlay, close,
    epub::{EpubReader, MIN_WIDTH, Target, WIDTH_STEP},
    move_in_list,
};
use crate::{input::Input, worker::Request};

impl EpubReader {
    pub(super) fn on_key(&mut self, key: KeyEvent) -> Outcome {
        match std::mem::take(&mut self.common.overlay) {
            Overlay::None => return self.on_page_key(key),
            Overlay::Help => {}
            Overlay::Toc { selected } => self.on_toc_key(selected, key),
            Overlay::SearchInput(input) => self.on_search_input_key(input, key),
            Overlay::SearchResults { selected } => {
                let count = self.search.as_ref().map_or(0, |search| search.hits.len());
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => {}
                    KeyCode::Enter => self.jump_to_hit(selected),
                    code => {
                        self.common.overlay = Overlay::SearchResults {
                            selected: move_in_list(selected, count, code),
                        };
                    }
                }
            }
            Overlay::Bookmarks { selected } => {
                if let Some(bookmark) = self.common.on_bookmarks_key(selected, key) {
                    let chapter = usize::try_from(bookmark.position.chapter).unwrap_or(0);
                    let block = usize::try_from(bookmark.position.offset).unwrap_or(0);
                    self.go_to(chapter, Target::Block(block));
                }
            }
            Overlay::GoTo(_) => {}
        }
        Outcome::Stay
    }

    fn on_page_key(&mut self, key: KeyEvent) -> Outcome {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match (key.code, control) {
            (KeyCode::Char('q') | KeyCode::Esc, false) => {
                let (position, fraction) = self.position();
                return close(&mut self.common, position, fraction);
            }
            (
                KeyCode::Char(' ' | 'l' | 'j') | KeyCode::Right | KeyCode::Down | KeyCode::PageDown,
                false,
            )
            | (KeyCode::Char('f' | 'd'), true) => self.next_page(),
            (
                KeyCode::Char('h' | 'k')
                | KeyCode::Left
                | KeyCode::Up
                | KeyCode::PageUp
                | KeyCode::Backspace,
                false,
            )
            | (KeyCode::Char('b' | 'u'), true) => self.previous_page(),
            (KeyCode::Char(']'), false) => {
                if self.chapter + 1 < self.chapters.len() {
                    self.go_to(self.chapter + 1, Target::Start);
                }
            }
            (KeyCode::Char('['), false) => {
                if self.chapter > 0 {
                    self.go_to(self.chapter - 1, Target::Start);
                } else {
                    self.go_to(0, Target::Start);
                }
            }
            (KeyCode::Char('g') | KeyCode::Home, false) => self.go_to(0, Target::Start),
            (KeyCode::Char('G') | KeyCode::End, false) => {
                self.go_to(self.chapters.len().saturating_sub(1), Target::End);
            }
            (KeyCode::Char('t'), false) => {
                if self.toc.is_empty() {
                    self.common.error("This book has no table of contents");
                } else {
                    self.common.overlay = Overlay::Toc {
                        selected: self.current_toc_entry(),
                    };
                }
            }
            (KeyCode::Char('/'), false) => {
                let query = self.search.as_ref().map(|search| search.query.clone());
                self.common.overlay = Overlay::SearchInput(Input::new(query.unwrap_or_default()));
            }
            (KeyCode::Char('n'), false) => self.step_hit(true),
            (KeyCode::Char('N'), false) => self.step_hit(false),
            (KeyCode::Char('m'), false) => {
                let (position, _) = self.position();
                let label = self.bookmark_label();
                self.common.add_bookmark(position, label);
            }
            (KeyCode::Char('b'), false) => {
                if self.common.bookmarks.is_empty() {
                    self.common.error("No bookmarks: press m to add one");
                } else {
                    self.common.overlay = Overlay::Bookmarks { selected: 0 };
                }
            }
            (KeyCode::Char('+' | '='), false) => {
                self.options.max_width = self.options.max_width.saturating_add(WIDTH_STEP);
                self.relayout();
            }
            (KeyCode::Char('-'), false) => {
                self.options.max_width = self
                    .options
                    .max_width
                    .min(self.geometry().width)
                    .saturating_sub(WIDTH_STEP)
                    .max(MIN_WIDTH);
                self.relayout();
            }
            (KeyCode::Char('?'), false) => self.common.overlay = Overlay::Help,
            _ => {}
        }
        Outcome::Stay
    }

    fn on_toc_key(&mut self, selected: usize, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q' | 't') => {}
            KeyCode::Enter => {
                let Some(entry) = self.toc.get(selected) else {
                    return;
                };
                match (entry.chapter, entry.fragment.clone()) {
                    (Some(chapter), Some(fragment)) => {
                        self.go_to(chapter, Target::Anchor(fragment));
                    }
                    (Some(chapter), None) => self.go_to(chapter, Target::Start),
                    (None, _) => self.common.error("This entry points outside the book"),
                }
            }
            code => {
                self.common.overlay = Overlay::Toc {
                    selected: move_in_list(selected, self.toc.len(), code),
                };
            }
        }
    }

    fn on_search_input_key(&mut self, mut input: Input, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {}
            KeyCode::Enter => {
                let query = input.value().trim().to_owned();
                if query.is_empty() {
                    self.common.overlay = Overlay::SearchInput(input);
                } else {
                    self.common.info(format!("Searching “{query}”…"));
                    self.common.requests.push(Request::Search(query));
                }
            }
            _ => {
                input.on_key(key);
                self.common.overlay = Overlay::SearchInput(input);
            }
        }
    }
}
