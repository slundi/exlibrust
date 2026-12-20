//! EPUB reader state: chapter loading, pagination, navigation, table of
//! contents, search and bookmarks.

use std::collections::{HashMap, hash_map::Entry};

use super::{
    Common, Overlay,
    layout::{Geometry, Layout, RowContent},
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
    pub(super) page: usize,
    pub(super) target: Target,
    pub(super) images: HashMap<(String, (u16, u16)), ImageState>,
    pub(super) search: Option<Search>,
    /// Block marked after a jump to a search result (chapter, block).
    pub(super) highlight: Option<(usize, usize)>,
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
            page: 0,
            target,
            images: HashMap::new(),
            search: None,
            highlight: None,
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
                (loaded.layout.first_block(self.page), within)
            }
            None => match self.target {
                Target::Block(block) => (block, 0.0),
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
        let block = loaded.layout.first_block(self.page);
        loaded.layout = Layout::new(
            &loaded.chapter.document,
            &loaded.chapter.image_sizes,
            geometry,
        );
        self.page = loaded.layout.page_of_block(block);
        self.images.clear();
        self.request_images();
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
        let last = layout.page_count().saturating_sub(1);
        self.page = match &self.target {
            Target::Start => 0,
            Target::End => last,
            Target::Block(block) => layout.page_of_block(*block),
            Target::Anchor(anchor) => chapter
                .document
                .anchor(anchor)
                .map_or(0, |block| layout.page_of_block(block)),
        };
        self.target = Target::Start;
        self.loaded = Some(Loaded { chapter, layout });
        self.images.clear();
        self.request_images();
    }

    /// Asks for the images of the current page not requested yet.
    fn request_images(&mut self) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        for row in loaded.layout.page_rows(self.page) {
            if let RowContent::Image { href, size } = &row.content
                && let Entry::Vacant(entry) = self.images.entry((href.clone(), *size))
            {
                entry.insert(ImageState::Pending);
                self.common.requests.push(Request::EpubImage {
                    href: href.clone(),
                    size: *size,
                });
            }
        }
    }

    /// Goes to a chapter (or a place in the current one).
    pub(super) fn go_to(&mut self, chapter: usize, target: Target) {
        if chapter >= self.chapters.len() {
            return;
        }
        if chapter == self.chapter
            && let Some(loaded) = &self.loaded
        {
            let layout = &loaded.layout;
            self.page = match target {
                Target::Start => 0,
                Target::End => layout.page_count().saturating_sub(1),
                Target::Block(block) => layout.page_of_block(block),
                Target::Anchor(anchor) => loaded
                    .chapter
                    .document
                    .anchor(&anchor)
                    .map_or(0, |block| layout.page_of_block(block)),
            };
            self.request_images();
            return;
        }
        self.chapter = chapter;
        self.loaded = None;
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

    pub(super) fn next_page(&mut self) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        if self.page + 1 < loaded.layout.page_count() {
            self.page += 1;
            self.request_images();
        } else if self.chapter + 1 < self.chapters.len() {
            self.go_to(self.chapter + 1, Target::Start);
        } else {
            self.common.info("End of the book");
        }
    }

    pub(super) fn previous_page(&mut self) {
        if self.loaded.is_none() {
            return;
        }
        if self.page > 0 {
            self.page -= 1;
            self.request_images();
        } else if self.chapter > 0 {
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
            .loaded
            .as_ref()
            .and_then(|loaded| {
                loaded
                    .layout
                    .page_rows(self.page)
                    .iter()
                    .find_map(|row| match &row.content {
                        RowContent::Text(line) => {
                            let text = line.to_string();
                            let text = text.trim_start_matches(['│', ' ']).trim();
                            (!text.is_empty()).then(|| text.to_owned())
                        }
                        _ => None,
                    })
            })
            .unwrap_or_default();
        let snippet: String = text.chars().take(LABEL_LENGTH).collect();
        format!("{} · {snippet}", self.chapter_title(self.chapter))
    }
}
