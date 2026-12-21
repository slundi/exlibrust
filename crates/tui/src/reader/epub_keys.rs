//! EPUB reader keys: page turns, chapters, table of contents, search,
//! bookmarks, links and text width.

use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::{
    Outcome, Overlay, close,
    epub::{EpubReader, MIN_WIDTH, Target, WIDTH_STEP},
    move_in_list,
};
use crate::{input::Input, keymap::EpubAction, worker::Request};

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
            Overlay::Links { links, selected } => self.on_links_key(links, selected, key),
            Overlay::Link { choice, selected } => self.on_link_key(choice, selected, key),
            Overlay::GoTo(_) => {}
        }
        Outcome::Stay
    }

    fn on_page_key(&mut self, key: KeyEvent) -> Outcome {
        let action = self.common.keymap.epub.action(key);
        // Esc is fixed: it always closes the book.
        if action == Some(EpubAction::Close) || (action.is_none() && key.code == KeyCode::Esc) {
            let (position, fraction) = self.position();
            return close(&mut self.common, position, fraction);
        }
        let Some(action) = action else {
            return Outcome::Stay;
        };
        match action {
            EpubAction::Close => {}
            EpubAction::NextPage => self.next_page(),
            EpubAction::PreviousPage => self.previous_page(),
            EpubAction::ScrollDown => self.scroll_down(),
            EpubAction::ScrollUp => self.scroll_up(),
            EpubAction::NextChapter => {
                if self.chapter + 1 < self.chapters.len() {
                    self.go_to(self.chapter + 1, Target::Start);
                }
            }
            EpubAction::PreviousChapter => {
                self.go_to(self.chapter.saturating_sub(1), Target::Start)
            }
            EpubAction::Start => self.go_to(0, Target::Start),
            EpubAction::End => self.go_to(self.chapters.len().saturating_sub(1), Target::End),
            EpubAction::Contents => {
                if self.toc.is_empty() {
                    self.common.error("This book has no table of contents");
                } else {
                    self.common.overlay = Overlay::Toc {
                        selected: self.current_toc_entry(),
                    };
                }
            }
            EpubAction::Search => {
                let query = self.search.as_ref().map(|search| search.query.clone());
                self.common.overlay = Overlay::SearchInput(Input::new(query.unwrap_or_default()));
            }
            EpubAction::NextMatch => self.step_hit(true),
            EpubAction::PreviousMatch => self.step_hit(false),
            EpubAction::Bookmark => {
                let (position, _) = self.position();
                let label = self.bookmark_label();
                self.common.add_bookmark(position, label);
            }
            EpubAction::Bookmarks => {
                let hint = self.common.keymap.epub.first(EpubAction::Bookmark);
                self.common.open_bookmarks(hint);
            }
            EpubAction::Links => self.show_links(),
            EpubAction::Back => self.back(),
            EpubAction::Wider => {
                self.options.max_width = self.options.max_width.saturating_add(WIDTH_STEP);
                self.relayout();
            }
            EpubAction::Narrower => {
                self.options.max_width = self
                    .options
                    .max_width
                    .min(self.geometry().width)
                    .saturating_sub(WIDTH_STEP)
                    .max(MIN_WIDTH);
                self.relayout();
            }
            EpubAction::Help => self.common.overlay = Overlay::Help,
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
