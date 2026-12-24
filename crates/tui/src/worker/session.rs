//! The book open in the reader: requests for chapters, images, search,
//! comic pages, thumbnails, progress and bookmarks.
//!
//! The session holds the opened record (EPUB or comic) and the decoded-page
//! cache; the library lock is only taken for catalogue reads and writes.

use std::{
    collections::HashMap,
    io::Cursor,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
};

use anyhow::{Context, Result, anyhow, bail};
use exlibrust_core::{
    AnyRecord, BlockKind, BookId, ComicRecord, Document, EpubRecord, Library, Limits,
    is_right_to_left,
};
use image::{DynamicImage, ImageReader, imageops::FilterType};
use ratatui::layout::Size;
use ratatui_image::{Resize, picker::Picker};
use tokio::sync::mpsc::UnboundedSender;

use super::{
    LoadedChapter, Message, OpenedBook, OpenedContent, Picture, Request, Response,
    pages::{PageCache, PageView, compose, shown_pages},
    send,
};

/// Search results kept per query.
const SEARCH_LIMIT: usize = 200;

/// The book currently open in the reader, shared by the background tasks.
pub type Shared = Arc<Mutex<Option<Session>>>;

/// An opened book.
pub struct Session {
    book: BookId,
    content: Content,
}

#[derive(Clone)]
enum Content {
    Epub(Arc<EpubRecord>),
    Comic(Arc<Comic>),
}

struct Comic {
    record: ComicRecord,
    cache: Mutex<PageCache>,
}

/// Orders the progress writes of the reader. Requests run concurrently on
/// the blocking pool, so an older save could land after a newer one (a
/// periodic save after the close, the place read lost): each request takes
/// a ticket when it is dispatched, and a write older than the last one
/// written for its book is dropped.
#[derive(Debug, Default)]
pub struct ProgressOrder {
    next: AtomicU64,
    written: Mutex<HashMap<BookId, u64>>,
}

impl ProgressOrder {
    /// A ticket for the request being dispatched, newer than every earlier
    /// one.
    pub fn ticket(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Runs `write` for book `id` unless a newer ticket was written for it;
    /// whether it ran. Writes are serialised.
    pub fn write(
        &self,
        id: BookId,
        ticket: u64,
        write: impl FnOnce() -> Result<()>,
    ) -> Result<bool> {
        let mut written = lock(&self.written)?;
        if written.get(&id).is_some_and(|last| *last > ticket) {
            log::debug!("book {id}: progress of an older request dropped");
            return Ok(false);
        }
        write()?;
        written.insert(id, ticket);
        Ok(true)
    }
}

/// What reader requests work with.
pub struct Resources<'context> {
    pub library: &'context Mutex<Library>,
    pub session: &'context Mutex<Option<Session>>,
    pub progress: &'context ProgressOrder,
    /// Ticket of the request, taken when it was dispatched.
    pub ticket: u64,
    pub picker: &'context Picker,
    pub limits: Limits,
    pub messages: &'context UnboundedSender<Message>,
}

/// Whether `request` is handled here rather than by `run`.
pub fn is_reader_request(request: &Request) -> bool {
    matches!(
        request,
        Request::Open(_)
            | Request::Chapter(_)
            | Request::EpubImage { .. }
            | Request::Search(_)
            | Request::PageView(_)
            | Request::Thumbnails { .. }
            | Request::SaveProgress { .. }
            | Request::AddBookmark { .. }
            | Request::RemoveBookmark { .. }
            | Request::Close { .. }
    )
}

/// Runs a reader request; answers go through `context.messages`.
pub fn handle(context: &Resources<'_>, request: Request) -> Result<()> {
    match request {
        Request::Open(id) => {
            let opened = open(context, id)?;
            send(context.messages, Response::Opened(Box::new(opened)));
        }
        Request::Chapter(index) => {
            let (book, record) = epub(context)?;
            let chapter = match record.read_chapter(index) {
                Ok(document) => {
                    let image_sizes = image_sizes(&record, &document);
                    LoadedChapter {
                        document,
                        image_sizes,
                    }
                }
                Err(error) => {
                    log::warn!("book {book}: cannot read chapter {index}: {error}");
                    LoadedChapter {
                        document: error_document(&format!("This chapter cannot be read: {error}")),
                        image_sizes: HashMap::new(),
                    }
                }
            };
            send(
                context.messages,
                Response::Chapter {
                    book,
                    index,
                    chapter: Box::new(chapter),
                },
            );
        }
        Request::EpubImage { href, size } => {
            let (book, record) = epub(context)?;
            let picture = record
                .read_resource(&href)
                .map_err(anyhow::Error::from)
                .and_then(|data| decode(&data))
                .and_then(|image| fit(context.picker, image, size))
                .inspect_err(|error| log::warn!("book {book}: image {href}: {error:#}"))
                .ok();
            send(
                context.messages,
                Response::EpubImage {
                    book,
                    href,
                    size,
                    picture,
                },
            );
        }
        Request::Search(query) => {
            let (book, record) = epub(context)?;
            let hits = record.search(&query, SEARCH_LIMIT)?;
            send(
                context.messages,
                Response::SearchResults { book, query, hits },
            );
        }
        Request::PageView(view) => page_view(context, &view)?,
        Request::Thumbnails { pages, size } => {
            let (book, comic) = comic(context)?;
            for page in pages {
                let picture = page_image(&comic, page, false)
                    .and_then(|image| fit(context.picker, (*image).clone(), size))
                    .inspect_err(|error| log::warn!("book {book}: page {page}: {error:#}"))
                    .ok();
                send(
                    context.messages,
                    Response::Thumbnail {
                        book,
                        page,
                        picture,
                    },
                );
            }
        }
        Request::SaveProgress {
            id,
            position,
            fraction,
        } => {
            context.progress.write(id, context.ticket, || {
                Ok(lock(context.library)?.set_progress(id, position, fraction)?)
            })?;
        }
        Request::AddBookmark {
            id,
            position,
            label,
        } => {
            let library = lock(context.library)?;
            library.add_bookmark(id, position, &label)?;
            let bookmarks = library.bookmarks(id)?;
            send(
                context.messages,
                Response::Bookmarks {
                    book: id,
                    bookmarks,
                },
            );
        }
        Request::RemoveBookmark { id, bookmark } => {
            let library = lock(context.library)?;
            library.remove_bookmark(bookmark)?;
            let bookmarks = library.bookmarks(id)?;
            send(
                context.messages,
                Response::Bookmarks {
                    book: id,
                    bookmarks,
                },
            );
        }
        Request::Close {
            id,
            position,
            fraction,
        } => {
            // Saved before the session ends: once closed, the place is kept.
            let saved = context.progress.write(id, context.ticket, || {
                Ok(lock(context.library)?.set_progress(id, position, fraction)?)
            });
            lock(context.session)?.take_if(|session| session.book == id);
            saved?;
        }
        other => bail!("not a reader request: {other:?}"),
    }
    Ok(())
}

/// Opens the first available file of a book and makes it the session.
fn open(context: &Resources<'_>, id: BookId) -> Result<OpenedBook> {
    let (book, progress, bookmarks) = {
        let library = lock(context.library)?;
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
        .ok_or_else(|| anyhow!("the file of this book is missing"))?;
    let record = exlibrust_core::open_with_limits(&file.path, context.limits)
        .with_context(|| format!("cannot open {}", file.path.display()))?;
    let (content, opened) = match record {
        AnyRecord::Epub(record) => {
            let chapters = record.chapters();
            if chapters.is_empty() {
                bail!("this book has no chapters");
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
                bail!("this comic has no pages");
            }
            let right_to_left = is_right_to_left(book.media_kind, record.reading_direction());
            (
                Content::Comic(Arc::new(Comic {
                    record,
                    cache: Mutex::default(),
                })),
                OpenedContent::Comic {
                    pages,
                    right_to_left,
                },
            )
        }
        _ => bail!("this format cannot be read yet"),
    };
    *lock(context.session)? = Some(Session { book: id, content });
    let font = context.picker.font_size();
    log::info!("opened book {id} ({})", file.path.display());
    Ok(OpenedBook {
        id,
        title: book.metadata.title.unwrap_or_else(|| "Untitled".to_owned()),
        content: opened,
        progress,
        bookmarks,
        font_size: (font.width, font.height),
    })
}

/// Draws the requested pages, then decodes the neighbours ahead of time.
fn page_view(context: &Resources<'_>, view: &PageView) -> Result<()> {
    let (book, comic) = comic(context)?;
    let mut decoded = Vec::with_capacity(view.pages.len());
    let mut failure = None;
    for &page in &view.pages {
        match page_image(&comic, page, true) {
            Ok(image) => decoded.push((page, image)),
            Err(error) => {
                log::warn!("book {book}: page {page}: {error:#}");
                failure.get_or_insert(page);
            }
        }
    }
    let response = if failure.is_some() || decoded.is_empty() {
        Response::PageView {
            book,
            generation: view.generation,
            shown: view.pages.first().copied().into_iter().collect(),
            picture: None,
            pan_step: (0.0, 0.0),
        }
    } else {
        decoded.truncate(shown_pages(&decoded));
        let mut images: Vec<&DynamicImage> = decoded.iter().map(|(_, image)| &**image).collect();
        if view.right_to_left {
            images.reverse();
        }
        let composed = compose(
            &images,
            view.size,
            context.picker.font_size(),
            view.fit,
            view.zoom,
            view.pan,
        );
        let picture = context
            .picker
            .new_protocol(
                composed.image,
                Size::new(view.size.0, view.size.1),
                Resize::Fit(None),
            )
            .map(Picture)
            .inspect_err(|error| log::warn!("cannot encode page: {error}"))
            .ok();
        Response::PageView {
            book,
            generation: view.generation,
            shown: decoded.iter().map(|(page, _)| *page).collect(),
            picture,
            pan_step: composed.pan_step,
        }
    };
    send(context.messages, response);

    // Prefetch: the next spread and the previous page.
    let last = view.pages.last().copied().unwrap_or_default();
    let first = view.pages.first().copied().unwrap_or_default();
    let neighbours = [Some(last + 1), Some(last + 2), first.checked_sub(1)];
    for page in neighbours.into_iter().flatten() {
        if page < comic.record.page_count()
            && !lock(&comic.cache)?.contains(page)
            && let Err(error) = page_image(&comic, page, true)
        {
            log::debug!("prefetch of page {page} failed: {error:#}");
        }
    }
    Ok(())
}

/// Decoded page, from the cache if possible; `keep` caches it.
fn page_image(comic: &Comic, page: usize, keep: bool) -> Result<Arc<DynamicImage>> {
    if let Some(image) = lock(&comic.cache)?.get(page) {
        return Ok(image);
    }
    let data = comic.record.read_page(page)?.data;
    let image = Arc::new(decode(&data)?);
    if keep {
        lock(&comic.cache)?.insert(page, Arc::clone(&image));
    }
    Ok(image)
}

/// Pixel sizes of the chapter's images, for the layout to reserve space.
/// Undecodable images (e.g. SVG) are left out and shown as their alt text.
fn image_sizes(record: &EpubRecord, document: &Document) -> HashMap<String, (u32, u32)> {
    let mut sizes = HashMap::new();
    for block in &document.blocks {
        let BlockKind::Image { href, .. } = &block.kind else {
            continue;
        };
        if sizes.contains_key(href) {
            continue;
        }
        let dimensions = record.read_resource(href).ok().and_then(|data| {
            ImageReader::new(Cursor::new(data))
                .with_guessed_format()
                .ok()?
                .into_dimensions()
                .ok()
        });
        match dimensions {
            Some(dimensions) => {
                sizes.insert(href.clone(), dimensions);
            }
            None => log::debug!("no size for image {href}"),
        }
    }
    sizes
}

pub(super) fn decode(data: &[u8]) -> Result<DynamicImage> {
    Ok(ImageReader::new(Cursor::new(data))
        .with_guessed_format()?
        .decode()?)
}

/// An image scaled down (never up) to fit `size` cells.
pub(super) fn fit(picker: &Picker, image: DynamicImage, size: (u16, u16)) -> Result<Picture> {
    Ok(Picture(picker.new_protocol(
        image,
        Size::new(size.0, size.1),
        Resize::Fit(Some(FilterType::Triangle)),
    )?))
}

fn error_document(message: &str) -> Document {
    Document {
        blocks: vec![exlibrust_core::Block {
            kind: BlockKind::Paragraph,
            content: vec![exlibrust_core::Inline {
                text: message.to_owned(),
                style: exlibrust_core::TextStyle {
                    italic: true,
                    ..exlibrust_core::TextStyle::default()
                },
                link: None,
            }],
            list_depth: 0,
            quote_depth: 0,
        }],
        ..Document::default()
    }
}

fn current(context: &Resources<'_>) -> Result<(BookId, Content)> {
    lock(context.session)?
        .as_ref()
        .map(|session| (session.book, session.content.clone()))
        .ok_or_else(|| anyhow!("no book is open"))
}

fn epub(context: &Resources<'_>) -> Result<(BookId, Arc<EpubRecord>)> {
    match current(context)? {
        (book, Content::Epub(record)) => Ok((book, record)),
        _ => bail!("the open book is not an EPUB"),
    }
}

fn comic(context: &Resources<'_>) -> Result<(BookId, Arc<Comic>)> {
    match current(context)? {
        (book, Content::Comic(comic)) => Ok((book, comic)),
        _ => bail!("the open book is not a comic"),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>> {
    mutex
        .lock()
        .map_err(|_| anyhow!("shared state is unusable after a crash in another task"))
}
