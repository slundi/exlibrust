//! EPUB reader state: chapter loading, pagination, line scrolling and page
//! turns, table of contents, search and bookmarks.

use std::collections::{HashMap, hash_map::Entry};

use super::{
    Common, Overlay,
    layout::{Geometry, Layout, Row, RowContent},
};
use crate::worker::{LoadedChapter, OpenedBook, OpenedContent, Picture, Request, Response};
use exlibrust_core::{Chapter, Position, ReaderOptions, SearchHit, TocEntry, reading_fraction};

/// Narrowest text column.
pub(super) const MIN_WIDTH: u16 = 20;
/// Text column change per `+` / `-`.
pub(super) const WIDTH_STEP: u16 = 10;
/// Rows taken by the title and status lines.
const CHROME_ROWS: u16 = 2;
/// Characters of page text used as a bookmark label.
const LABEL_LENGTH: usize = 48;

/// Where to go once a chapter is laid out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Target {
    Start,
    End,
    Block(usize),
    /// First row of a block at the top of the screen (back from a link).
    Top(usize),
    Anchor(String),
}

/// Image of the current page.
#[derive(Debug)]
pub(super) enum ImageState {
    Pending,
    Ready(Picture),
    Failed,
}

/// The chapter on screen.
#[derive(Debug)]
pub(super) struct Loaded {
    pub(super) chapter: LoadedChapter,
    pub(super) layout: Layout,
}

/// What one screen row of the text column shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Shown<'a> {
    /// A row of the layout, with its index.
    Row(usize, &'a Row),
    /// The line marking the end of a page.
    Separator,
}

/// Search results of the last query.
#[derive(Debug, Default)]
pub(super) struct Search {
    pub(super) query: String,
    pub(super) hits: Vec<SearchHit>,
    pub(super) current: usize,
}

/// Reader of a reflowable book.
#[derive(Debug)]
pub struct EpubReader {
    pub(super) common: Common,
    pub(super) chapters: Vec<Chapter>,
    pub(super) toc: Vec<TocEntry>,
    pub(super) font: (u16, u16),
    pub(super) options: ReaderOptions,
    pub(super) chapter: usize,
    pub(super) loaded: Option<Loaded>,
    /// First row on screen; line scrolling moves it by one, page turns to
    /// the start of a page.
    pub(super) top: usize,
    /// Page holding `top`, for the status line and the reading progress.
    pub(super) page: usize,
    pub(super) target: Target,
    pub(super) images: HashMap<(String, (u16, u16)), ImageState>,
    pub(super) search: Option<Search>,
    /// Block marked after a jump to a search result (chapter, block).
    pub(super) highlight: Option<(usize, usize)>,
    /// Places left by following links (chapter, block), latest last.
    pub(super) back: Vec<(usize, usize)>,
}

impl EpubReader {
    pub(super) fn new(opened: OpenedBook, screen: (u16, u16), options: ReaderOptions) -> Self {
        let common = Common::new(&opened, screen);
        let (chapters, toc) = match opened.content {
            OpenedContent::Epub { chapters, toc } => (chapters, toc),
            OpenedContent::Comic { .. } => (Vec::new(), Vec::new()),
        };
        let (chapter, target) = match opened.progress {
            Some(progress) => {
                let chapter = usize::try_from(progress.position.chapter).unwrap_or(0);
                let block = usize::try_from(progress.position.offset).unwrap_or(0);
                if chapter < chapters.len() {
                    (chapter, Target::Block(block))
                } else {
                    (0, Target::Start)
                }
            }
            None => (0, Target::Start),
        };
        let mut reader = Self {
            common,
            chapters,
            toc,
            font: opened.font_size,
            options,
            chapter,
            loaded: None,
            top: 0,
            page: 0,
            target,
            images: HashMap::new(),
            search: None,
            highlight: None,
            back: Vec::new(),
        };
        reader.common.requests.push(Request::Chapter(chapter));
        reader
    }

    /// Text column and page size for the current screen.
    pub(super) fn geometry(&self) -> Geometry {
        let (columns, rows) = self.common.screen;
        let available = columns.saturating_sub(self.options.margin.saturating_mul(2));
        Geometry {
            width: self
                .options
                .max_width
                .min(available)
                .max(MIN_WIDTH.min(columns)),
            height: rows.saturating_sub(CHROME_ROWS).max(1),
            font: self.font,
        }
    }

    /// Current place and estimated part read.
    pub(super) fn position(&self) -> (Position, f32) {
        let (offset, within) = match &self.loaded {
            Some(loaded) => {
                let pages = loaded.layout.page_count();
                #[allow(clippy::cast_precision_loss)] // page counts are small
                let within = (self.page + 1) as f32 / pages as f32;
                (loaded.layout.block_of_row(self.top), within)
            }
            None => match self.target {
                Target::Block(block) | Target::Top(block) => (block, 0.0),
                _ => (0, 0.0),
            },
        };
        (
            Position {
                chapter: u32::try_from(self.chapter).unwrap_or(u32::MAX),
                offset: u32::try_from(offset).unwrap_or(u32::MAX),
            },
            reading_fraction(&self.chapters, self.chapter, within),
        )
    }

    pub(super) fn resize(&mut self, screen: (u16, u16)) {
        self.common.screen = screen;
        self.relayout();
    }

    /// Lays the chapter out again, staying on the same text.
    pub(super) fn relayout(&mut self) {
        let geometry = self.geometry();
        let Some(loaded) = &mut self.loaded else {
            return;
        };
        if loaded.layout.geometry == geometry {
            return;
        }
        let block = loaded.layout.block_of_row(self.top);
        loaded.layout = Layout::new(
            &loaded.chapter.document,
            &loaded.chapter.image_sizes,
            geometry,
        );
        let row = loaded.layout.row_of_block(block);
        self.images.clear();
        self.show_row(row);
    }

    /// Puts row `row` at the top of the screen.
    fn show_row(&mut self, row: usize) {
        if let Some(loaded) = &self.loaded {
            self.top = row.min(loaded.layout.rows.len().saturating_sub(1));
            self.page = loaded.layout.page_of_row(self.top);
        }
        self.request_images();
    }

    /// Row of `target` in the loaded chapter. Blocks and anchors land on the
    /// start of the page holding them, so page turns stay aligned and no
    /// text above them is skipped.
    fn target_row(&self, target: &Target) -> usize {
        let Some(loaded) = &self.loaded else {
            return 0;
        };
        let layout = &loaded.layout;
        let page_of = |block| layout.page_start(layout.page_of_row(layout.row_of_block(block)));
        match target {
            Target::Start => 0,
            Target::End => layout.page_start(layout.page_count().saturating_sub(1)),
            Target::Block(block) => page_of(*block),
            Target::Top(block) => layout.row_of_block(*block),
            Target::Anchor(anchor) => loaded.chapter.document.anchor(anchor).map_or(0, page_of),
        }
    }

    /// The screen rows of the text column, from `top`: layout rows, and a
    /// separator before each page start when the option is on.
    pub(super) fn shown(&self) -> Vec<Shown<'_>> {
        let Some(loaded) = &self.loaded else {
            return Vec::new();
        };
        let height = usize::from(self.geometry().height);
        let layout = &loaded.layout;
        let mut shown = Vec::with_capacity(height);
        for (index, row) in layout.rows.iter().enumerate().skip(self.top) {
            if self.options.page_separator && index != self.top && layout.starts_page(index) {
                shown.push(Shown::Separator);
            }
            if shown.len() >= height {
                break;
            }
            shown.push(Shown::Row(index, row));
        }
        shown.truncate(height);
        shown
    }

    /// The last row of the chapter is on screen.
    fn at_bottom(&self) -> bool {
        let Some(loaded) = &self.loaded else {
            return true;
        };
        let last = self.shown().iter().rev().find_map(|shown| match shown {
            Shown::Row(index, _) => Some(*index),
            Shown::Separator => None,
        });
        last.is_none_or(|index| index + 1 >= loaded.layout.rows.len())
    }

    pub(super) fn on_response(&mut self, response: Response) -> Option<Response> {
        match response {
            Response::Chapter {
                book,
                index,
                chapter,
            } => {
                if book == self.common.id && index == self.chapter {
                    self.chapter_loaded(*chapter);
                }
            }
            Response::EpubImage {
                book,
                href,
                size,
                picture,
            } => {
                if book == self.common.id {
                    let state = picture.map_or(ImageState::Failed, ImageState::Ready);
                    self.images.insert((href, size), state);
                }
            }
            Response::SearchResults { book, query, hits } => {
                if book == self.common.id {
                    if hits.is_empty() {
                        self.common.error(format!("“{query}” not found"));
                    } else {
                        self.common
                            .info(format!("{} matches for “{query}”", hits.len()));
                        self.common.overlay = Overlay::SearchResults { selected: 0 };
                    }
                    self.search = Some(Search {
                        query,
                        hits,
                        current: 0,
                    });
                }
            }
            other => return Some(other),
        }
        None
    }

    fn chapter_loaded(&mut self, chapter: LoadedChapter) {
        let layout = Layout::new(&chapter.document, &chapter.image_sizes, self.geometry());
        self.loaded = Some(Loaded { chapter, layout });
        let target = std::mem::replace(&mut self.target, Target::Start);
        let row = self.target_row(&target);
        self.images.clear();
        self.show_row(row);
    }

    /// Asks for the images on screen not requested yet.
    fn request_images(&mut self) {
        let wanted: Vec<(String, (u16, u16))> = self
            .shown()
            .iter()
            .filter_map(|shown| match shown {
                Shown::Row(
                    _,
                    Row {
                        content: RowContent::Image { href, size },
                        ..
                    },
                ) => Some((href.clone(), *size)),
                _ => None,
            })
            .collect();
        for (href, size) in wanted {
            if let Entry::Vacant(entry) = self.images.entry((href.clone(), size)) {
                entry.insert(ImageState::Pending);
                self.common.requests.push(Request::EpubImage { href, size });
            }
        }
    }

    /// Goes to a chapter (or a place in the current one).
    pub(super) fn go_to(&mut self, chapter: usize, target: Target) {
        if chapter >= self.chapters.len() {
            return;
        }
        if chapter == self.chapter && self.loaded.is_some() {
            let row = self.target_row(&target);
            self.show_row(row);
            return;
        }
        self.chapter = chapter;
        self.loaded = None;
        self.top = 0;
        self.page = 0;
        self.target = target;
        self.common.requests.push(Request::Chapter(chapter));
        let request = self.save_request();
        self.common.requests.push(request);
    }

    fn save_request(&self) -> Request {
        let (position, fraction) = self.position();
        Request::SaveProgress {
            id: self.common.id,
            position,
            fraction,
        }
    }

    /// Start of the next page, or the next chapter.
    pub(super) fn next_page(&mut self) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        let next = self.page + 1;
        if next < loaded.layout.page_count() {
            let row = loaded.layout.page_start(next);
            self.show_row(row);
        } else {
            self.next_chapter();
        }
    }

    /// Start of the current page when scrolled into it, else of the page
    /// before, or the end of the previous chapter.
    pub(super) fn previous_page(&mut self) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        let start = loaded.layout.page_start(self.page);
        if self.top > start {
            self.show_row(start);
        } else if self.page > 0 {
            let row = loaded.layout.page_start(self.page - 1);
            self.show_row(row);
        } else {
            self.previous_chapter();
        }
    }

    /// One row down, or the next chapter once its end is on screen.
    pub(super) fn scroll_down(&mut self) {
        if self.loaded.is_none() {
            return;
        }
        if self.at_bottom() {
            self.next_chapter();
        } else {
            self.show_row(self.top + 1);
        }
    }

    /// One row up, or the end of the previous chapter.
    pub(super) fn scroll_up(&mut self) {
        if self.loaded.is_none() {
            return;
        }
        if self.top > 0 {
            self.show_row(self.top - 1);
        } else {
            self.previous_chapter();
        }
    }

    fn next_chapter(&mut self) {
        if self.chapter + 1 < self.chapters.len() {
            self.go_to(self.chapter + 1, Target::Start);
        } else {
            self.common.info("End of the book");
        }
    }

    fn previous_chapter(&mut self) {
        if self.chapter > 0 {
            self.go_to(self.chapter - 1, Target::End);
        } else {
            self.common.info("Start of the book");
        }
    }

    /// Index in the table of contents of the entry for the current chapter.
    pub(super) fn current_toc_entry(&self) -> usize {
        self.toc
            .iter()
            .rposition(|entry| entry.chapter.is_some_and(|chapter| chapter <= self.chapter))
            .unwrap_or(0)
    }

    /// Title of a chapter (its first ToC entry, or its number).
    pub(super) fn chapter_title(&self, chapter: usize) -> String {
        self.chapters
            .get(chapter)
            .and_then(|entry| entry.title.clone())
            .unwrap_or_else(|| format!("Chapter {}", chapter + 1))
    }

    pub(super) fn jump_to_hit(&mut self, index: usize) {
        let Some(search) = &mut self.search else {
            return;
        };
        let Some(hit) = search.hits.get(index) else {
            return;
        };
        search.current = index;
        let (chapter, block) = (hit.chapter, hit.block);
        let total = search.hits.len();
        self.highlight = Some((chapter, block));
        self.common.info(format!("Match {}/{total}", index + 1));
        self.go_to(chapter, Target::Block(block));
    }

    pub(super) fn step_hit(&mut self, forward: bool) {
        let Some(search) = &self.search else {
            self.common.error("No search yet: press /");
            return;
        };
        let count = search.hits.len();
        if count == 0 {
            self.common.error(format!("“{}” not found", search.query));
            return;
        }
        let next = if forward {
            (search.current + 1) % count
        } else {
            (search.current + count - 1) % count
        };
        self.jump_to_hit(next);
    }

    pub(super) fn bookmark_label(&self) -> String {
        let text: String = self
            .shown()
            .iter()
            .find_map(|shown| match shown {
                Shown::Row(
                    _,
                    Row {
                        content: RowContent::Text(line),
                        ..
                    },
                ) => {
                    let text = line.to_string();
                    let text = text.trim_start_matches(['│', ' ']).trim();
                    (!text.is_empty()).then(|| text.to_owned())
                }
                _ => None,
            })
            .unwrap_or_default();
        let snippet: String = text.chars().take(LABEL_LENGTH).collect();
        format!("{} · {snippet}", self.chapter_title(self.chapter))
    }
}
