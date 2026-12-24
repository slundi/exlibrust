//! The reader session: the book opened (EPUB or comic) stays in the state;
//! chapters, searches, spreads, links, progress and bookmarks are asked
//! with its id, so a request for a book that is no longer open is refused.
//! Chapter images and comic pages come through the URI scheme
//! ([`crate::protocol`]), not over IPC.

use std::{io::Cursor, sync::Arc};

use anyhow::{Context, Result};
use exlibrust_core::{
    AnyRecord, BlockMatches, BookId, Bookmark, BookmarkId, Chapter, Document, LinkTarget, Position,
    Progress, SearchHit, Spreads, TocEntry, is_right_to_left, reading_fraction, resolve_link,
    shown_count,
};
use image::ImageReader;
use serde::Serialize;
use tauri::{AppHandle, Runtime, State};
use tauri_plugin_opener::OpenerExt;

use crate::{
    error::{CommandError, ErrorKind, reject},
    state::{AppState, Comic, Content, Generated, Session, Stream, blocking, generated, lock},
};

/// Search results kept per query.
const SEARCH_LIMIT: usize = 200;

/// A book opened in the reader.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OpenedBook {
    /// Catalogue id, sent back with every reader request.
    pub id: BookId,
    /// Title shown above the reader.
    pub title: String,
    /// Chapters or pages.
    pub content: OpenedContent,
    /// Where reading stopped last time.
    pub progress: Option<Progress>,
    /// Saved places.
    pub bookmarks: Vec<Bookmark>,
}

/// What the reader shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OpenedContent {
    /// An EPUB: its reading order and table of contents.
    Epub {
        /// Spine items.
        chapters: Vec<Chapter>,
        /// Table of contents.
        toc: Vec<TocEntry>,
    },
    /// A comic or manga.
    Comic {
        /// Page count.
        pages: usize,
        /// Pages of a spread go from right to left (manga).
        right_to_left: bool,
    },
}

/// The pages shown together from a page, and where page turns go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Spread {
    /// Shown pages, in reading order (one, or two in double mode unless one
    /// is a landscape scan).
    pub pages: Vec<usize>,
    /// First page of the next spread.
    pub next: Option<usize>,
    /// First page of the previous spread.
    pub previous: Option<usize>,
}

/// Where a link of a chapter leads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Link {
    /// A chapter of the book, at the element `fragment`.
    Chapter {
        /// Chapter index.
        index: usize,
        /// Element id.
        fragment: Option<String>,
    },
    /// A web page or an e-mail address (opened with [`open_url`]).
    Web {
        /// The URL.
        url: String,
    },
    /// Nowhere (another scheme, a non-chapter file, an empty link).
    Other,
}

/// Opens the first available file of a book and makes it the session.
pub fn open(state: &AppState, id: BookId) -> Result<OpenedBook> {
    let (book, progress, bookmarks) = {
        let library = state.library()?;
        (
            library.book(id)?,
            library.progress(id)?,
            library.bookmarks(id)?,
        )
    };
    let file = book
        .files
        .iter()
        .find(|file| !file.missing && file.path.is_file())
        .ok_or_else(|| reject(ErrorKind::NotFound, "the file of this book is missing"))?;
    let record = exlibrust_core::open_with_limits(&file.path, state.import.limits)
        .with_context(|| format!("cannot open {}", file.path.display()))?;
    let (content, opened) = match record {
        AnyRecord::Epub(record) => {
            let chapters = record.chapters();
            if chapters.is_empty() {
                return Err(reject(ErrorKind::Invalid, "this book has no chapters"));
            }
            let toc = record.toc();
            (
                Content::Epub(Arc::from(record)),
                OpenedContent::Epub { chapters, toc },
            )
        }
        AnyRecord::Comic(record) => {
            let pages = record.page_count();
            if pages == 0 {
                return Err(reject(ErrorKind::Invalid, "this comic has no pages"));
            }
            let right_to_left = is_right_to_left(book.media_kind, record.reading_direction());
            (
                Content::Comic(Arc::new(Comic {
                    record,
                    sizes: std::sync::Mutex::default(),
                    thumbnails: std::sync::Mutex::default(),
                })),
                OpenedContent::Comic {
                    pages,
                    right_to_left,
                },
            )
        }
        _ => {
            return Err(reject(
                ErrorKind::Unavailable,
                "this format cannot be read yet",
            ));
        }
    };
    *lock(&state.session)? = Some(Session { book: id, content });
    log::info!("opened book {id} ({})", file.path.display());
    Ok(OpenedBook {
        id,
        title: book.metadata.title.unwrap_or_else(|| "Untitled".to_owned()),
        content: opened,
        progress,
        bookmarks,
    })
}

/// The record of the open book, if it is `id`.
pub fn current(state: &AppState, id: BookId) -> Result<Content> {
    lock(&state.session)?
        .as_ref()
        .filter(|session| session.book == id)
        .map(|session| session.content.clone())
        .ok_or_else(|| reject(ErrorKind::Unavailable, "this book is not open"))
}

/// The open EPUB `id`.
pub fn epub(state: &AppState, id: BookId) -> Result<Arc<exlibrust_core::EpubRecord>> {
    match current(state, id)? {
        Content::Epub(record) => Ok(record),
        Content::Comic(_) => Err(reject(ErrorKind::Invalid, "the open book is not an EPUB")),
    }
}

/// The open comic `id`.
pub fn comic(state: &AppState, id: BookId) -> Result<Arc<Comic>> {
    match current(state, id)? {
        Content::Comic(comic) => Ok(comic),
        Content::Epub(_) => Err(reject(ErrorKind::Invalid, "the open book is not a comic")),
    }
}

/// Chapter `index` of the open EPUB.
pub fn chapter(state: &AppState, id: BookId, index: usize) -> Result<Document> {
    epub(state, id)?
        .read_chapter(index)
        .with_context(|| format!("cannot read chapter {}", index + 1))
}

/// Where `query` matches in chapter `index` of the open EPUB, to highlight
/// the text (character ranges of each block's plain text).
pub fn matches(
    state: &AppState,
    id: BookId,
    index: usize,
    query: &str,
) -> Result<Vec<BlockMatches>> {
    Ok(chapter(state, id, index)?.match_ranges(query))
}

/// The part of the open book read at `within` (0 to 1) of chapter
/// `chapter`, chapters weighted by size; a comic is one chapter.
pub fn fraction(state: &AppState, id: BookId, chapter: usize, within: f32) -> Result<f32> {
    Ok(match current(state, id)? {
        Content::Epub(record) => reading_fraction(&record.chapters(), chapter, within),
        Content::Comic(_) => within.clamp(0.0, 1.0),
    })
}

/// Matches of `query` in the open EPUB, unless a newer search was asked.
pub fn search(
    state: &AppState,
    id: BookId,
    query: &str,
    generation: u64,
) -> Result<Generated<Vec<SearchHit>>> {
    let record = epub(state, id)?;
    generated(&state.generations, Stream::Search, generation, || {
        Ok(record.search(query, SEARCH_LIMIT)?)
    })
}

/// The spread of the open comic holding `page` (aligned in `double` mode),
/// unless a newer page turn was asked.
pub fn spread(
    state: &AppState,
    id: BookId,
    page: usize,
    double: bool,
    generation: u64,
) -> Result<Generated<Spread>> {
    let comic = comic(state, id)?;
    generated(&state.generations, Stream::Pages, generation, || {
        let spreads = Spreads {
            page_count: comic.record.page_count(),
            double,
        };
        let first = spreads.align(page.min(spreads.page_count.saturating_sub(1)));
        let mut pages = spreads.pages(first);
        let sizes = pages
            .iter()
            .map(|page| {
                // A page whose size cannot be read (AVIF, a damaged file)
                // counts as portrait: the spread is still shown.
                page_size(&comic, *page).unwrap_or_else(|error| {
                    log::debug!("book {id}: {error:#}");
                    UNKNOWN_SIZE
                })
            })
            .collect::<Vec<_>>();
        pages.truncate(shown_count(&sizes));
        let last = pages.last().copied().unwrap_or(first);
        Ok(Spread {
            next: spreads.next(first, last),
            previous: spreads.previous(first),
            pages,
        })
    })
}

/// Size assumed for a page whose header cannot be read (portrait).
const UNKNOWN_SIZE: (u32, u32) = (2, 3);

/// Pixel size of a page, read from its header once.
fn page_size(comic: &Comic, page: usize) -> Result<(u32, u32)> {
    if let Some(size) = lock(&comic.sizes)?.get(&page) {
        return Ok(*size);
    }
    let data = comic.record.read_page(page)?.data;
    let size = ImageReader::new(Cursor::new(data))
        .with_guessed_format()?
        .into_dimensions()
        .with_context(|| format!("cannot read the size of page {}", page + 1))?;
    lock(&comic.sizes)?.insert(page, size);
    Ok(size)
}

/// Where `href`, a link of chapter `chapter` of the open EPUB, leads.
pub fn link(state: &AppState, id: BookId, chapter: usize, href: &str) -> Result<Link> {
    let chapters = epub(state, id)?.chapters();
    Ok(match resolve_link(&chapters, chapter, href) {
        LinkTarget::Chapter { index, fragment } => Link::Chapter { index, fragment },
        LinkTarget::Web(url) => Link::Web { url },
        _ => Link::Other,
    })
}

/// `url` when it is a web page or an e-mail address (`http`, `https`,
/// `mailto`, as [`resolve_link`] decides).
pub fn web_url(url: &str) -> Result<String> {
    match resolve_link(&[], 0, url) {
        LinkTarget::Web(url) => Ok(url),
        _ => Err(reject(
            ErrorKind::Invalid,
            "only web pages and e-mail addresses can be opened",
        )),
    }
}

/// The chapter of a position as an index.
fn chapter_index(position: Position) -> usize {
    usize::try_from(position.chapter).unwrap_or(usize::MAX)
}

/// Saves the reading position and closes the session if it is `id` (even
/// when the save fails; saved first, so a closed book has its place kept).
pub fn close(state: &AppState, id: BookId, position: Position, fraction: f32) -> Result<()> {
    let saved = state
        .library()
        .and_then(|library| Ok(library.set_progress(id, position, fraction)?));
    lock(&state.session)?.take_if(|session| session.book == id);
    saved?;
    log::info!("closed book {id}");
    Ok(())
}

/// Bookmarks of `id` after adding one.
pub fn bookmark(
    state: &AppState,
    id: BookId,
    position: Position,
    label: &str,
) -> Result<Vec<Bookmark>> {
    let library = state.library()?;
    library.add_bookmark(id, position, label)?;
    Ok(library.bookmarks(id)?)
}

/// Bookmarks of `id` after removing `bookmark`.
pub fn unbookmark(state: &AppState, id: BookId, bookmark: BookmarkId) -> Result<Vec<Bookmark>> {
    let library = state.library()?;
    library.remove_bookmark(bookmark)?;
    Ok(library.bookmarks(id)?)
}

/// Opens a book in the reader (the previous one is closed).
#[tauri::command]
pub async fn open_book(state: State<'_, AppState>, id: BookId) -> Result<OpenedBook, CommandError> {
    let state = state.inner().clone();
    blocking(move || open(&state, id)).await
}

/// A chapter of the open EPUB; its images are `…/epub/<book>/<path>` URLs.
#[tauri::command]
pub async fn read_chapter(
    state: State<'_, AppState>,
    id: BookId,
    index: usize,
) -> Result<Document, CommandError> {
    let state = state.inner().clone();
    blocking(move || chapter(&state, id, index)).await
}

/// Where `query` matches in a chapter of the open EPUB (highlights).
#[tauri::command]
pub async fn chapter_matches(
    state: State<'_, AppState>,
    id: BookId,
    index: usize,
    query: String,
) -> Result<Vec<BlockMatches>, CommandError> {
    let state = state.inner().clone();
    blocking(move || matches(&state, id, index, &query)).await
}

/// Searches the open EPUB; `value` is `null` when a newer search was asked.
#[tauri::command]
pub async fn search_book(
    state: State<'_, AppState>,
    id: BookId,
    query: String,
    generation: u64,
) -> Result<Generated<Vec<SearchHit>>, CommandError> {
    let state = state.inner().clone();
    state.generations.begin(Stream::Search, generation);
    blocking(move || search(&state, id, &query, generation)).await
}

/// The spread of the open comic holding `page`; `value` is `null` when a
/// newer page turn was asked.
#[tauri::command]
pub async fn comic_spread(
    state: State<'_, AppState>,
    id: BookId,
    page: usize,
    double: bool,
    generation: u64,
) -> Result<Generated<Spread>, CommandError> {
    let state = state.inner().clone();
    state.generations.begin(Stream::Pages, generation);
    blocking(move || spread(&state, id, page, double, generation)).await
}

/// Where a link of a chapter leads.
#[tauri::command]
pub async fn follow_link(
    state: State<'_, AppState>,
    id: BookId,
    chapter: usize,
    href: String,
) -> Result<Link, CommandError> {
    let state = state.inner().clone();
    blocking(move || link(&state, id, chapter, &href)).await
}

/// Opens a web page or an e-mail address in the default program; other
/// schemes are refused. The opener runs on the Rust side: the webview has
/// no opener permission.
#[tauri::command]
pub async fn open_url<R: Runtime>(app: AppHandle<R>, url: String) -> Result<(), CommandError> {
    blocking(move || {
        let url = web_url(&url)?;
        app.opener()
            .open_url(&url, None::<&str>)
            .with_context(|| format!("cannot open {url}"))
    })
    .await
}

/// Saves the reading position of the open book; `within` is the part of the
/// chapter read (the book fraction is worked out from it, see [`fraction`]).
#[tauri::command]
pub async fn save_progress(
    state: State<'_, AppState>,
    id: BookId,
    position: Position,
    within: f32,
) -> Result<(), CommandError> {
    let state = state.inner().clone();
    blocking(move || {
        let fraction = fraction(&state, id, chapter_index(position), within)?;
        Ok(state.library()?.set_progress(id, position, fraction)?)
    })
    .await
}

/// Adds a bookmark; answers the book's bookmarks.
#[tauri::command]
pub async fn add_bookmark(
    state: State<'_, AppState>,
    id: BookId,
    position: Position,
    label: String,
) -> Result<Vec<Bookmark>, CommandError> {
    let state = state.inner().clone();
    blocking(move || bookmark(&state, id, position, &label)).await
}

/// Removes a bookmark; answers the book's bookmarks.
#[tauri::command]
pub async fn remove_bookmark(
    state: State<'_, AppState>,
    id: BookId,
    bookmark: BookmarkId,
) -> Result<Vec<Bookmark>, CommandError> {
    let state = state.inner().clone();
    blocking(move || unbookmark(&state, id, bookmark)).await
}

/// Saves the reading position (`within`: part of the chapter read) and
/// closes the book.
#[tauri::command]
pub async fn close_book(
    state: State<'_, AppState>,
    id: BookId,
    position: Position,
    within: f32,
) -> Result<(), CommandError> {
    let state = state.inner().clone();
    blocking(move || {
        let fraction = fraction(&state, id, chapter_index(position), within)?;
        close(&state, id, position, fraction)
    })
    .await
}

/// Page sizes known for the open comic, for tests.
#[cfg(test)]
fn known_sizes(comic: &Comic) -> std::collections::HashMap<usize, (u32, u32)> {
    comic.sizes.lock().unwrap().clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{error::CommandError, test_support::Fixture};

    fn kind(error: anyhow::Error) -> ErrorKind {
        CommandError::from(error).kind
    }

    #[test]
    fn test_open_epub_lists_chapters_and_reads_them() {
        let fixture = Fixture::new("reader-epub");
        let opened = open(&fixture.state, fixture.epub).unwrap();
        assert_eq!(opened.title, "Dune");
        let OpenedContent::Epub { chapters, .. } = &opened.content else {
            panic!("an EPUB opens as chapters");
        };
        assert_eq!(chapters.len(), 2);
        let json = serde_json::to_value(&opened).unwrap();
        assert_eq!(json["content"]["kind"], "epub");
        let document = chapter(&fixture.state, fixture.epub, 1).unwrap();
        assert!(document.to_text().contains("sleeper"));
        assert_eq!(
            kind(chapter(&fixture.state, fixture.epub, 9).unwrap_err()),
            ErrorKind::NotFound
        );
        // Requests for another book are refused.
        assert_eq!(
            kind(chapter(&fixture.state, fixture.comic, 0).unwrap_err()),
            ErrorKind::Unavailable
        );
        assert_eq!(
            kind(spread(&fixture.state, fixture.epub, 0, false, 0).unwrap_err()),
            ErrorKind::Invalid
        );
    }

    #[test]
    fn test_matches_locate_the_text_to_highlight() {
        let fixture = Fixture::new("reader-matches");
        open(&fixture.state, fixture.epub).unwrap();
        let found = matches(&fixture.state, fixture.epub, 0, "MUST").unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].block, 1);
        assert_eq!(found[0].ranges, vec![10..14]);
        let json = serde_json::to_value(&found).unwrap();
        assert_eq!(json[0]["ranges"][0]["start"], 10);
        assert!(matches(&fixture.state, fixture.comic, 0, "must").is_err());
    }

    #[test]
    fn test_fraction_weights_chapters_and_reads_comics_as_one() {
        let fixture = Fixture::new("reader-fraction");
        let state = &fixture.state;
        open(state, fixture.epub).unwrap();
        let start = fraction(state, fixture.epub, 0, 0.0).unwrap();
        let middle = fraction(state, fixture.epub, 1, 0.0).unwrap();
        let end = fraction(state, fixture.epub, 1, 1.0).unwrap();
        assert!(start.abs() < f32::EPSILON);
        assert!(middle > 0.0 && middle < 1.0, "{middle}");
        assert!((end - 1.0).abs() < f32::EPSILON);
        open(state, fixture.comic).unwrap();
        assert!((fraction(state, fixture.comic, 0, 0.25).unwrap() - 0.25).abs() < f32::EPSILON);
        assert!((fraction(state, fixture.comic, 0, 3.0).unwrap() - 1.0).abs() < f32::EPSILON);
        assert_eq!(
            kind(fraction(state, fixture.epub, 0, 0.5).unwrap_err()),
            ErrorKind::Unavailable
        );
        assert_eq!(
            chapter_index(Position {
                chapter: 3,
                offset: 9
            }),
            3
        );
    }

    #[test]
    fn test_search_finds_text_and_drops_stale_searches() {
        let fixture = Fixture::new("reader-search");
        open(&fixture.state, fixture.epub).unwrap();
        fixture.state.generations.begin(Stream::Search, 3);
        let hits = search(&fixture.state, fixture.epub, "spice", 3).unwrap();
        assert_eq!(hits.value.unwrap()[0].chapter, 0);
        assert_eq!(
            search(&fixture.state, fixture.epub, "spice", 2)
                .unwrap()
                .value,
            None
        );
    }

    #[test]
    fn test_links_resolve_inside_the_book_or_to_the_web() {
        let fixture = Fixture::new("reader-links");
        open(&fixture.state, fixture.epub).unwrap();
        assert_eq!(
            link(&fixture.state, fixture.epub, 0, "/OEBPS/two.xhtml#end").unwrap(),
            Link::Chapter {
                index: 1,
                fragment: Some("end".into())
            }
        );
        assert_eq!(
            link(&fixture.state, fixture.epub, 0, "https://example.org/dune").unwrap(),
            Link::Web {
                url: "https://example.org/dune".into()
            }
        );
        assert_eq!(
            link(&fixture.state, fixture.epub, 0, "javascript:alert(1)").unwrap(),
            Link::Other
        );
        assert_eq!(web_url("mailto:a@b.c").unwrap(), "mailto:a@b.c");
        assert!(web_url("file:///etc/passwd").is_err());
        assert!(web_url("javascript:alert(1)").is_err());
    }

    #[test]
    fn test_comic_spreads_leave_landscape_pages_alone() {
        let fixture = Fixture::new("reader-comic");
        let opened = open(&fixture.state, fixture.comic).unwrap();
        assert_eq!(
            opened.content,
            OpenedContent::Comic {
                pages: 4,
                right_to_left: false
            }
        );
        let state = &fixture.state;
        let cover = spread(state, fixture.comic, 0, true, 1)
            .unwrap()
            .value
            .unwrap();
        assert_eq!(cover.pages, [0]);
        assert_eq!((cover.previous, cover.next), (None, Some(1)));
        // Page 2 (index 1) is landscape: shown alone, pairs start anew.
        let landscape = spread(state, fixture.comic, 2, true, 2)
            .unwrap()
            .value
            .unwrap();
        assert_eq!(landscape.pages, [1]);
        assert_eq!(landscape.next, Some(2));
        let pair = spread(state, fixture.comic, 2, false, 3)
            .unwrap()
            .value
            .unwrap();
        assert_eq!(pair.pages, [2]);
        let last = spread(state, fixture.comic, 3, true, 4)
            .unwrap()
            .value
            .unwrap();
        assert_eq!(last.pages, [3]);
        assert_eq!(last.next, None);
        state.generations.begin(Stream::Pages, 9);
        assert_eq!(
            spread(state, fixture.comic, 0, true, 5).unwrap().value,
            None
        );
        let Content::Comic(comic) = current(state, fixture.comic).unwrap() else {
            panic!("the comic is open");
        };
        assert_eq!(known_sizes(&comic).get(&1), Some(&(60, 30)));
    }

    #[test]
    fn test_progress_bookmarks_and_close() {
        let fixture = Fixture::new("reader-progress");
        let state = &fixture.state;
        open(state, fixture.epub).unwrap();
        let position = Position {
            chapter: 1,
            offset: 0,
        };
        let marks = bookmark(state, fixture.epub, position, "Caladan").unwrap();
        assert_eq!(marks.len(), 1);
        assert!(
            unbookmark(state, fixture.epub, marks[0].id)
                .unwrap()
                .is_empty()
        );
        close(state, fixture.epub, position, 0.5).unwrap();
        assert!(current(state, fixture.epub).is_err());
        let reopened = open(state, fixture.epub).unwrap();
        assert_eq!(reopened.progress.unwrap().position, position);
    }

    #[test]
    fn test_open_refuses_a_book_without_its_file() {
        let fixture = Fixture::new("reader-missing");
        let path = fixture
            .state
            .library()
            .unwrap()
            .book(fixture.comic)
            .unwrap()
            .files[0]
            .path
            .clone();
        std::fs::remove_file(path).unwrap();
        let error = open(&fixture.state, fixture.comic).unwrap_err();
        assert_eq!(kind(error), ErrorKind::NotFound);
    }
}
