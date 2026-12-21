//! Comic and manga reader state: page turns (left-to-right or manga order),
//! double-page spreads, fit modes, zoom and pan, thumbnails, go to page.

use std::collections::HashMap;

use exlibrust_core::Position;
use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::{Common, Outcome, Overlay, close};
use crate::{
    input::Input,
    keymap::ComicAction,
    worker::{Fit, OpenedBook, OpenedContent, PageView, Picture, Request, Response},
};

/// Zoom change per `+` / `-`, in percent.
const ZOOM_STEP: u16 = 25;
/// Strongest zoom, in percent.
const ZOOM_MAX: u16 = 400;
/// Height of the thumbnail strip (images and page numbers).
pub(super) const STRIP_ROWS: u16 = 8;
/// Width of one thumbnail slot, separator included.
pub(super) const SLOT_COLUMNS: u16 = 12;

/// Reader of a comic or manga.
#[derive(Debug)]
pub struct ComicReader {
    pub(super) common: Common,
    pub(super) pages: usize,
    pub(super) right_to_left: bool,
    /// First page of what is shown.
    pub(super) page: usize,
    pub(super) spread: bool,
    pub(super) fit: Fit,
    pub(super) zoom: u16,
    pub(super) pan: (f32, f32),
    pub(super) pan_step: (f32, f32),
    pub(super) generation: u64,
    /// Pages in the current picture.
    pub(super) shown: Vec<usize>,
    pub(super) picture: Option<Picture>,
    pub(super) loading: bool,
    pub(super) failed: bool,
    /// Thumbnails by page, when the strip is open (`None`: requested).
    pub(super) thumbnails: Option<HashMap<usize, Option<Picture>>>,
}

impl ComicReader {
    pub(super) fn new(opened: OpenedBook, screen: (u16, u16)) -> Self {
        let common = Common::new(&opened, screen);
        let (pages, right_to_left) = match opened.content {
            OpenedContent::Comic {
                pages,
                right_to_left,
            } => (pages, right_to_left),
            OpenedContent::Epub { .. } => (0, false),
        };
        let page = opened
            .progress
            .map(|progress| usize::try_from(progress.position.offset).unwrap_or(0))
            .filter(|page| *page < pages)
            .unwrap_or(0);
        let mut reader = Self {
            common,
            pages,
            right_to_left,
            page,
            spread: false,
            fit: Fit::Page,
            zoom: 100,
            pan: (0.0, 0.0),
            pan_step: (0.0, 0.0),
            generation: 0,
            shown: vec![page],
            picture: None,
            loading: false,
            failed: false,
            thumbnails: None,
        };
        reader.request_view();
        reader
    }

    /// Cells available to the page picture (columns, rows).
    pub(super) fn viewport(&self) -> (u16, u16) {
        let (columns, rows) = self.common.screen;
        let strip = if self.thumbnails.is_some() {
            STRIP_ROWS
        } else {
            0
        };
        (columns.max(1), rows.saturating_sub(1 + strip).max(1))
    }

    pub(super) fn position(&self) -> (Position, f32) {
        let last_shown = self
            .shown
            .last()
            .copied()
            .unwrap_or(self.page)
            .max(self.page);
        #[allow(clippy::cast_precision_loss)] // page counts are small
        let fraction = (last_shown + 1) as f32 / self.pages.max(1) as f32;
        (
            Position {
                chapter: 0,
                offset: u32::try_from(self.page).unwrap_or(u32::MAX),
            },
            fraction,
        )
    }

    pub(super) fn resize(&mut self, screen: (u16, u16)) {
        self.common.screen = screen;
        self.request_view();
        self.request_thumbnails();
    }

    /// Pages to show from `self.page`.
    fn requested_pages(&self) -> Vec<usize> {
        if self.spread && self.page > 0 && self.page + 1 < self.pages {
            vec![self.page, self.page + 1]
        } else {
            vec![self.page]
        }
    }

    fn request_view(&mut self) {
        self.generation += 1;
        self.loading = true;
        let pages = self.requested_pages();
        self.common.requests.push(Request::PageView(PageView {
            generation: self.generation,
            pages,
            right_to_left: self.right_to_left,
            size: self.viewport(),
            fit: self.fit,
            zoom: self.zoom,
            pan: self.pan,
        }));
    }

    /// Pages around the current one that fit in the strip.
    pub(super) fn strip_pages(&self) -> std::ops::Range<usize> {
        let slots = usize::from((self.common.screen.0 / SLOT_COLUMNS).max(1));
        let start = self
            .page
            .saturating_sub(slots / 2)
            .min(self.pages.saturating_sub(slots));
        start..(start + slots).min(self.pages)
    }

    fn request_thumbnails(&mut self) {
        let range = self.strip_pages();
        let Some(thumbnails) = &mut self.thumbnails else {
            return;
        };
        let missing: Vec<usize> = range
            .filter(|page| !thumbnails.contains_key(page))
            .collect();
        if missing.is_empty() {
            return;
        }
        for page in &missing {
            thumbnails.insert(*page, None);
        }
        self.common.requests.push(Request::Thumbnails {
            pages: missing,
            size: (SLOT_COLUMNS - 2, STRIP_ROWS - 2),
        });
    }

    /// Shows `page` (aligned to its spread) from the top-left corner.
    fn show(&mut self, page: usize) {
        self.go_to(if self.spread {
            spread_start(page)
        } else {
            page
        });
    }

    /// Shows the pages from `page` from the top-left corner.
    fn go_to(&mut self, page: usize) {
        self.page = page;
        self.pan = (0.0, 0.0);
        self.shown = self.requested_pages();
        self.request_view();
        self.request_thumbnails();
    }

    fn next_page(&mut self) {
        let next = self
            .shown
            .last()
            .copied()
            .unwrap_or(self.page)
            .max(self.page)
            + 1;
        if next < self.pages {
            // No re-alignment: after a landscape page, pairs start anew.
            self.go_to(next);
        } else {
            self.common.info("Last page");
        }
    }

    fn previous_page(&mut self) {
        if self.page == 0 {
            self.common.info("First page");
        } else {
            let previous = if self.spread && self.page > 1 {
                self.page.saturating_sub(2).max(1)
            } else {
                self.page - 1
            };
            self.go_to(previous);
        }
    }

    /// Pans by one step on an axis; `false` when already at that edge.
    fn pan_by(&mut self, horizontal: bool, forward: bool) -> bool {
        let (value, step) = if horizontal {
            (&mut self.pan.0, self.pan_step.0)
        } else {
            (&mut self.pan.1, self.pan_step.1)
        };
        let at_edge = if forward {
            *value >= 1.0
        } else {
            *value <= 0.0
        };
        if step <= 0.0 || at_edge {
            return false;
        }
        *value = if forward {
            (*value + step).min(1.0)
        } else {
            (*value - step).max(0.0)
        };
        self.request_view();
        true
    }

    fn set_zoom(&mut self, zoom: u16) {
        self.zoom = zoom.clamp(100, ZOOM_MAX);
        self.request_view();
    }

    pub(super) fn on_response(&mut self, response: Response) -> Option<Response> {
        match response {
            Response::PageView {
                book,
                generation,
                shown,
                picture,
                pan_step,
            } => {
                if book == self.common.id && generation == self.generation {
                    self.loading = false;
                    self.failed = picture.is_none();
                    self.picture = picture;
                    self.shown = shown;
                    self.pan_step = pan_step;
                }
            }
            Response::Thumbnail {
                book,
                page,
                picture,
            } => {
                if book == self.common.id
                    && let Some(thumbnails) = &mut self.thumbnails
                {
                    thumbnails.insert(page, picture);
                }
            }
            other => return Some(other),
        }
        None
    }

    pub(super) fn on_key(&mut self, key: KeyEvent) -> Outcome {
        match std::mem::take(&mut self.common.overlay) {
            Overlay::None => return self.on_page_key(key),
            Overlay::GoTo(input) => self.on_go_to_key(input, key),
            Overlay::Bookmarks { selected } => {
                if let Some(bookmark) = self.common.on_bookmarks_key(selected, key) {
                    let page = usize::try_from(bookmark.position.offset).unwrap_or(0);
                    self.show(page.min(self.pages.saturating_sub(1)));
                }
            }
            Overlay::Help
            | Overlay::Toc { .. }
            | Overlay::SearchInput(_)
            | Overlay::SearchResults { .. }
            | Overlay::Links { .. }
            | Overlay::Link { .. } => {}
        }
        Outcome::Stay
    }

    fn on_page_key(&mut self, key: KeyEvent) -> Outcome {
        let action = self.common.keymap.comic.action(key);
        // Esc is fixed: it always closes the book.
        if action == Some(ComicAction::Close) || (action.is_none() && key.code == KeyCode::Esc) {
            let (position, fraction) = self.position();
            return close(&mut self.common, position, fraction);
        }
        let Some(action) = action else {
            return Outcome::Stay;
        };
        match action {
            ComicAction::Close => {}
            ComicAction::NextPage => self.next_page(),
            ComicAction::PreviousPage => self.previous_page(),
            // In manga order, the page on the left comes next.
            ComicAction::PageRight if self.right_to_left => self.previous_page(),
            ComicAction::PageRight => self.next_page(),
            ComicAction::PageLeft if self.right_to_left => self.next_page(),
            ComicAction::PageLeft => self.previous_page(),
            ComicAction::ScrollDown => {
                if !self.pan_by(false, true) {
                    self.next_page();
                }
            }
            ComicAction::ScrollUp => {
                if !self.pan_by(false, false) {
                    self.previous_page();
                }
            }
            ComicAction::ScrollRight => {
                if !self.pan_by(true, true) {
                    self.common.info("Right edge");
                }
            }
            ComicAction::ScrollLeft => {
                if !self.pan_by(true, false) {
                    self.common.info("Left edge");
                }
            }
            ComicAction::First => self.show(0),
            ComicAction::Last => self.show(self.pages.saturating_sub(1)),
            ComicAction::Fit => {
                self.fit = self.fit.next();
                self.zoom = 100;
                self.pan = (0.0, 0.0);
                self.common.info(self.fit.name());
                self.request_view();
            }
            ComicAction::ZoomIn => self.set_zoom(self.zoom.saturating_add(ZOOM_STEP)),
            ComicAction::ZoomOut => self.set_zoom(self.zoom.saturating_sub(ZOOM_STEP)),
            ComicAction::ZoomReset => {
                self.pan = (0.0, 0.0);
                self.set_zoom(100);
            }
            ComicAction::Spread => {
                self.spread = !self.spread;
                self.common.info(if self.spread {
                    "Double pages"
                } else {
                    "Single page"
                });
                self.show(self.page);
            }
            ComicAction::Direction => {
                self.right_to_left = !self.right_to_left;
                self.common.info(if self.right_to_left {
                    "Right to left (manga)"
                } else {
                    "Left to right"
                });
                self.request_view();
            }
            ComicAction::Thumbnails => {
                self.thumbnails = match self.thumbnails {
                    Some(_) => None,
                    None => Some(HashMap::new()),
                };
                self.request_view();
                self.request_thumbnails();
            }
            ComicAction::GoTo => self.common.overlay = Overlay::GoTo(Input::default()),
            ComicAction::Bookmark => {
                let (position, _) = self.position();
                let label = format!("Page {}", self.page + 1);
                self.common.add_bookmark(position, label);
            }
            ComicAction::Bookmarks => {
                let hint = self.common.keymap.comic.first(ComicAction::Bookmark);
                self.common.open_bookmarks(hint);
            }
            ComicAction::Help => self.common.overlay = Overlay::Help,
        }
        Outcome::Stay
    }

    fn on_go_to_key(&mut self, mut input: Input, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {}
            KeyCode::Enter => match input.value().trim().parse::<usize>() {
                Ok(number) if (1..=self.pages).contains(&number) => self.show(number - 1),
                _ => {
                    self.common
                        .error(format!("Type a page number from 1 to {}", self.pages));
                    self.common.overlay = Overlay::GoTo(input);
                }
            },
            KeyCode::Char(character) if !character.is_ascii_digit() => {
                self.common.overlay = Overlay::GoTo(input);
            }
            _ => {
                input.on_key(key);
                self.common.overlay = Overlay::GoTo(input);
            }
        }
    }
}

/// First page of the spread holding `page`: the cover is alone, then pages
/// go by pairs (1-2, 3-4, …).
pub(super) fn spread_start(page: usize) -> usize {
    if page == 0 { 0 } else { page - (page - 1) % 2 }
}
