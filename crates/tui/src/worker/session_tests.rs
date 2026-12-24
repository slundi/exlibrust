//! Reader requests end to end: open, chapters, images, search, comic pages,
//! thumbnails, progress and bookmarks.

use std::{fs, io::Write, path::Path};

use exlibrust_core::{BlockKind, BookQuery, LibraryMode, Position};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use super::*;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "exlibrust-tui-session-{name}-{}",
            std::process::id()
        ));
        if path.exists() {
            fs::remove_dir_all(&path).unwrap();
        }
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn png(width: u32, height: u32, red: u8) -> Vec<u8> {
    let mut data = Vec::new();
    image::RgbImage::from_pixel(width, height, image::Rgb([red, 20, 20]))
        .write_to(
            &mut std::io::Cursor::new(&mut data),
            image::ImageFormat::Png,
        )
        .unwrap();
    data
}

fn write_zip(path: &Path, files: &[(&str, &[u8])]) {
    let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, content) in files {
        zip.start_file(*name, options).unwrap();
        zip.write_all(content).unwrap();
    }
    zip.finish().unwrap();
}

const CONTAINER: &str = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
<rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;
const OPF: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
<dc:identifier id="uid">urn:uuid:session</dc:identifier><dc:title>Arrakis</dc:title><dc:language>en</dc:language>
</metadata>
<manifest>
<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
<item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/>
<item id="c2" href="c2.xhtml" media-type="application/xhtml+xml"/>
<item id="pic" href="pic.png" media-type="image/png"/>
</manifest>
<spine><itemref idref="c1"/><itemref idref="c2"/></spine>
</package>"#;
const NAV: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body>
<nav epub:type="toc"><ol><li><a href="c1.xhtml">Desert</a></li><li><a href="c2.xhtml">Spice</a></li></ol></nav>
</body></html>"#;
const CHAPTER_ONE: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml"><body>
<h1>Desert</h1><p>Sand everywhere.</p><img src="pic.png" alt="dune"/><img src="missing.png" alt="gone"/></body></html>"#;
const CHAPTER_TWO: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml"><body>
<h1>Spice</h1><p>The spice must flow.</p></body></html>"#;

fn write_epub(path: &Path) {
    let picture = png(40, 20, 200);
    write_zip(
        path,
        &[
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", CONTAINER.as_bytes()),
            ("OEBPS/content.opf", OPF.as_bytes()),
            ("OEBPS/nav.xhtml", NAV.as_bytes()),
            ("OEBPS/c1.xhtml", CHAPTER_ONE.as_bytes()),
            ("OEBPS/c2.xhtml", CHAPTER_TWO.as_bytes()),
            ("OEBPS/pic.png", &picture),
        ],
    );
}

fn write_cbz(path: &Path) {
    let portrait = png(30, 45, 10);
    let landscape = png(90, 45, 250);
    let info = "<ComicInfo><Series>Akira</Series><Manga>YesAndRightToLeft</Manga></ComicInfo>";
    write_zip(
        path,
        &[
            ("01.png", &portrait),
            ("02.png", &portrait),
            ("03.png", &landscape),
            ("04.png", b"not an image"),
            ("ComicInfo.xml", info.as_bytes()),
        ],
    );
}

async fn next(receiver: &mut UnboundedReceiver<Message>) -> Response {
    loop {
        match receiver.recv().await.expect("worker channel open") {
            Message::Worker(Response::Progress(_)) => {}
            Message::Worker(response) => return response,
            Message::Terminal(_) | Message::InputClosed => panic!("unexpected input"),
        }
    }
}

/// A worker over a library holding the two fixtures; returns the ids of
/// the EPUB and the comic.
async fn setup(dir: &TempDir) -> (Worker, UnboundedReceiver<Message>, BookId, BookId) {
    let sources = dir.0.join("sources");
    fs::create_dir_all(&sources).unwrap();
    write_epub(&sources.join("arrakis.epub"));
    write_cbz(&sources.join("akira.cbz"));
    let library = Library::create(&dir.0.join("library"), LibraryMode::Referenced).unwrap();
    let (sender, mut receiver) = unbounded_channel();
    let worker = Worker::new(
        library,
        ImportOptions::default(),
        Picker::halfblocks(),
        sender,
    );
    worker.dispatch(Request::Import {
        paths: vec![sources],
        in_place: false,
    });
    assert!(matches!(
        next(&mut receiver).await,
        Response::Imported { added: 2, .. }
    ));
    worker.dispatch(Request::Books {
        generation: 1,
        query: BookQuery::default(),
    });
    let Response::Books { books, .. } = next(&mut receiver).await else {
        panic!("expected books");
    };
    let id = |title: &str| {
        books
            .iter()
            .find(|book| book.title.as_deref() == Some(title))
            .unwrap()
            .id
    };
    (worker, receiver, id("Arrakis"), id("Akira"))
}

async fn open(
    worker: &Worker,
    receiver: &mut UnboundedReceiver<Message>,
    id: BookId,
) -> Box<OpenedBook> {
    worker.dispatch(Request::Open(id));
    match next(receiver).await {
        Response::Opened(opened) => opened,
        Response::Failed(message) => panic!("open failed: {message}"),
        _ => panic!("expected an opened book"),
    }
}

#[tokio::test]
async fn test_epub_session_reads_chapters_images_and_search() {
    let dir = TempDir::new("epub");
    let (worker, mut receiver, epub, _) = setup(&dir).await;
    let opened = open(&worker, &mut receiver, epub).await;
    assert_eq!(opened.title, "Arrakis");
    assert!(opened.progress.is_none() && opened.bookmarks.is_empty());
    assert_eq!(opened.font_size, (10, 20), "half-block font size");
    let OpenedContent::Epub { chapters, toc } = &opened.content else {
        panic!("expected an EPUB");
    };
    assert_eq!(chapters.len(), 2);
    assert_eq!(toc[1].label, "Spice");

    worker.dispatch(Request::Chapter(0));
    let Response::Chapter {
        book,
        index,
        chapter,
    } = next(&mut receiver).await
    else {
        panic!("expected a chapter");
    };
    assert_eq!((book, index), (epub, 0));
    let image = chapter
        .document
        .blocks
        .iter()
        .find_map(|block| match &block.kind {
            BlockKind::Image { href, .. } => Some(href.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(chapter.image_sizes.get(&image), Some(&(40, 20)));
    assert_eq!(
        chapter.image_sizes.len(),
        1,
        "the missing image has no size"
    );

    worker.dispatch(Request::EpubImage {
        href: image.clone(),
        size: (4, 1),
    });
    let Response::EpubImage { href, picture, .. } = next(&mut receiver).await else {
        panic!("expected an image");
    };
    assert_eq!(href, image);
    assert!(picture.is_some_and(|picture| picture.0.size().width <= 4));
    worker.dispatch(Request::EpubImage {
        href: "/OEBPS/missing.png".into(),
        size: (4, 1),
    });
    assert!(matches!(
        next(&mut receiver).await,
        Response::EpubImage { picture: None, .. }
    ));

    worker.dispatch(Request::Chapter(9));
    let Response::Chapter { chapter, .. } = next(&mut receiver).await else {
        panic!("expected a chapter");
    };
    assert!(
        chapter.document.blocks[0]
            .plain_text()
            .contains("cannot be read")
    );

    worker.dispatch(Request::Search("SPICE must".into()));
    let Response::SearchResults { hits, query, .. } = next(&mut receiver).await else {
        panic!("expected search results");
    };
    assert_eq!(query, "SPICE must");
    assert_eq!((hits[0].chapter, hits[0].block), (1, 1));

    worker.dispatch(Request::PageView(PageView {
        generation: 1,
        pages: vec![0],
        right_to_left: false,
        size: (10, 10),
        fit: Fit::Page,
        zoom: 100,
        pan: (0.0, 0.0),
    }));
    let Response::Failed(message) = next(&mut receiver).await else {
        panic!("expected a failure");
    };
    assert!(message.contains("not a comic"), "{message}");
}

#[tokio::test]
async fn test_comic_session_draws_pages_spreads_and_thumbnails() {
    let dir = TempDir::new("comic");
    let (worker, mut receiver, epub, comic) = setup(&dir).await;
    let opened = open(&worker, &mut receiver, comic).await;
    assert!(matches!(
        opened.content,
        OpenedContent::Comic {
            pages: 4,
            right_to_left: true
        }
    ));

    let view = |generation, pages: Vec<usize>| {
        Request::PageView(PageView {
            generation,
            pages,
            right_to_left: true,
            size: (20, 10),
            fit: Fit::Width,
            zoom: 100,
            pan: (0.0, 0.0),
        })
    };
    worker.dispatch(view(1, vec![1, 2]));
    let Response::PageView {
        generation,
        shown,
        picture,
        pan_step,
        ..
    } = next(&mut receiver).await
    else {
        panic!("expected a page view");
    };
    assert_eq!(
        (generation, shown),
        (1, vec![1]),
        "landscape page 3 shown alone"
    );
    assert!(picture.is_some());
    assert!(pan_step.1 > 0.0, "fit width overflows vertically");

    worker.dispatch(view(2, vec![0, 1]));
    let Response::PageView { shown, .. } = next(&mut receiver).await else {
        panic!("expected a page view");
    };
    assert_eq!(shown, vec![0, 1]);

    worker.dispatch(view(3, vec![3]));
    assert!(matches!(
        next(&mut receiver).await,
        Response::PageView { picture: None, .. }
    ));

    worker.dispatch(Request::Thumbnails {
        pages: vec![0, 3],
        size: (6, 4),
    });
    let mut thumbnails = Vec::new();
    for _ in 0..2 {
        let Response::Thumbnail { page, picture, .. } = next(&mut receiver).await else {
            panic!("expected a thumbnail");
        };
        thumbnails.push((page, picture.is_some()));
    }
    assert_eq!(thumbnails, [(0, true), (3, false)]);

    worker.dispatch(Request::Chapter(0));
    let Response::Failed(message) = next(&mut receiver).await else {
        panic!("expected a failure");
    };
    assert!(message.contains("not an EPUB"), "{message}");

    // Closing another book keeps this session.
    worker.dispatch(Request::Close {
        id: epub,
        position: Position::default(),
        fraction: 0.0,
    });
    worker.dispatch(Request::Thumbnails {
        pages: vec![1],
        size: (6, 4),
    });
    assert!(matches!(
        next(&mut receiver).await,
        Response::Thumbnail { page: 1, .. }
    ));
}

#[tokio::test]
async fn test_progress_and_bookmarks_are_saved_and_restored() {
    let dir = TempDir::new("progress");
    let (worker, mut receiver, epub, _) = setup(&dir).await;
    open(&worker, &mut receiver, epub).await;
    let place = Position {
        chapter: 1,
        offset: 2,
    };
    worker.dispatch(Request::AddBookmark {
        id: epub,
        position: place,
        label: "Spice".into(),
    });
    let Response::Bookmarks { book, bookmarks } = next(&mut receiver).await else {
        panic!("expected bookmarks");
    };
    assert_eq!((book, bookmarks.len()), (epub, 1));
    worker.dispatch(Request::SaveProgress {
        id: epub,
        position: Position::default(),
        fraction: 0.1,
    });
    worker.dispatch(Request::Close {
        id: epub,
        position: place,
        fraction: 0.75,
    });
    // The session is gone once closed.
    let failure = loop {
        worker.dispatch(Request::Chapter(0));
        match next(&mut receiver).await {
            Response::Failed(message) => break message,
            Response::Chapter { .. } => tokio::task::yield_now().await,
            _ => panic!("unexpected answer"),
        }
    };
    assert!(failure.contains("no book is open"), "{failure}");

    let opened = open(&worker, &mut receiver, epub).await;
    let progress = opened.progress.unwrap();
    assert_eq!(progress.position, place);
    assert!((progress.fraction - 0.75).abs() < 1e-6);
    worker.dispatch(Request::RemoveBookmark {
        id: epub,
        bookmark: opened.bookmarks[0].id,
    });
    assert!(matches!(
        next(&mut receiver).await,
        Response::Bookmarks { bookmarks, .. } if bookmarks.is_empty()
    ));

    worker.dispatch(Request::Open(BookId(999)));
    assert!(matches!(next(&mut receiver).await, Response::Failed(_)));
}

#[test]
fn test_reader_requests_are_routed_to_the_session() {
    assert!(session::is_reader_request(&Request::Search("x".into())));
    assert!(!session::is_reader_request(&Request::CheckFiles));
    assert_eq!(
        format!(
            "{:?}",
            Picture(
                Picker::halfblocks()
                    .new_protocol(
                        image::DynamicImage::new_rgb8(20, 40),
                        ratatui::layout::Size::new(4, 4),
                        ratatui_image::Resize::Fit(None),
                    )
                    .unwrap()
            )
        ),
        "Picture(2x2)"
    );
}

#[test]
fn test_progress_order_drops_writes_older_than_the_last_one() {
    let order = session::ProgressOrder::default();
    let (older, newer) = (order.ticket(), order.ticket());
    assert!(newer > older);
    let mut written = Vec::new();
    // The newer request (the close) runs first: the older save is dropped.
    assert!(
        order
            .write(BookId(1), newer, || {
                written.push(newer);
                Ok(())
            })
            .unwrap()
    );
    assert!(
        !order
            .write(BookId(1), older, || {
                written.push(older);
                Ok(())
            })
            .unwrap()
    );
    // Another book keeps its own order.
    assert!(order.write(BookId(2), older, || Ok(())).unwrap());
    // A failed write leaves the last ticket as it was.
    let later = order.ticket();
    assert!(
        order
            .write(BookId(1), later, || Err(anyhow!("disk full")))
            .is_err()
    );
    assert!(order.write(BookId(1), newer, || Ok(())).unwrap());
    assert_eq!(written, [newer]);
}
