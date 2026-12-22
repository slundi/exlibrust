//! Worker tests: online metadata without the network (offline client, a
//! local server for covers), matches applied, no online access.

use std::{
    fs,
    io::{Cursor, Read, Write},
    net::TcpListener,
    path::PathBuf,
    thread,
};

use exlibrust_core::{
    ApiKeys, BookId, BookMetadata, Candidate, FieldSet, HttpClient, ImportOptions, Library,
    LibraryMode,
    http::{HttpOptions, ResponseCache},
};
use ratatui_image::picker::Picker;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use super::{
    FetchCounts, Message, Request, Response, Worker,
    write_tests::{CHAPTER, CONTAINER, next, write_zip},
};

/// A temporary folder holding a referenced library with one EPUB, "Dune".
struct Fixture {
    dir: PathBuf,
    id: BookId,
}

impl Fixture {
    fn new(name: &str) -> (Self, Library) {
        let dir = std::env::temp_dir().join(format!(
            "exlibrust-tui-metadata-{name}-{}",
            std::process::id()
        ));
        if dir.exists() {
            fs::remove_dir_all(&dir).unwrap();
        }
        let sources = dir.join("sources");
        fs::create_dir_all(&sources).unwrap();
        let package = r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="uid">urn:uuid:dune</dc:identifier><dc:title>Dune</dc:title><dc:creator>Frank Herbert</dc:creator><dc:language>en</dc:language></metadata><manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c"/></spine></package>"#;
        write_zip(
            &sources.join("dune.epub"),
            &[
                ("mimetype", "application/epub+zip"),
                ("META-INF/container.xml", CONTAINER),
                ("content.opf", package),
                ("c.xhtml", CHAPTER),
            ],
        );
        let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();
        let report = library
            .import(
                std::slice::from_ref(&sources),
                &ImportOptions::default(),
                &|_| {},
            )
            .unwrap();
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        let id = report.added[0];
        (Self { dir, id }, library)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).unwrap();
    }
}

fn worker(library: Library, client: Option<HttpClient>) -> (Worker, UnboundedReceiver<Message>) {
    let (sender, receiver) = unbounded_channel();
    let worker = Worker::new(
        library,
        ImportOptions::default(),
        Picker::halfblocks(),
        sender,
    );
    let worker = match client {
        Some(client) => worker.with_online(client, ApiKeys::default()),
        None => worker,
    };
    (worker, receiver)
}

/// Answers from the cache only, and there is none: every provider fails.
fn offline() -> HttpClient {
    let options = HttpOptions {
        offline: true,
        ..HttpOptions::default()
    };
    HttpClient::new(options, None).unwrap()
}

/// Serves `answers` (status line and body), one per connection, on a local
/// port; returns its address.
fn serve(answers: Vec<(&'static str, Vec<u8>)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for (status, body) in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 4096];
            let read = stream.read(&mut request).unwrap();
            assert!(read > 0);
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&body).unwrap();
        }
    });
    address
}

fn candidate(provider: &'static str, cover_url: Option<String>) -> Box<Candidate> {
    Box::new(Candidate {
        provider,
        provider_id: "OL1W".into(),
        metadata: BookMetadata {
            title: Some("Dune".into()),
            ..BookMetadata::default()
        },
        cover_url,
    })
}

async fn cover(
    worker: &Worker,
    receiver: &mut UnboundedReceiver<Message>,
    candidate: Box<Candidate>,
) -> bool {
    worker.dispatch(Request::CandidateCover {
        id: BookId(7),
        index: 2,
        candidate,
        size: (8, 4),
    });
    let Response::CandidateCover { id, index, picture } = next(receiver).await else {
        panic!("expected a cover");
    };
    assert_eq!((id, index), (BookId(7), 2));
    picture.is_some()
}

#[tokio::test]
async fn test_fetch_offline_reports_the_provider_failures() {
    let (fixture, library) = Fixture::new("offline");
    let (worker, mut receiver) = worker(library, Some(offline()));

    worker.dispatch(Request::FetchMetadata(fixture.id));
    let Response::Candidates(found) = next(&mut receiver).await else {
        panic!("expected candidates");
    };
    assert_eq!(found.id, fixture.id);
    assert_eq!(found.target.metadata.title.as_deref(), Some("Dune"));
    assert!(found.ranked.is_empty());
    assert!(!found.certain);
    assert!(!found.failures.is_empty());

    worker.dispatch(Request::FetchMany(vec![fixture.id, BookId(999)]));
    for expected in 0..2 {
        let Response::FetchProgress { done, total } = next(&mut receiver).await else {
            panic!("expected progress");
        };
        assert_eq!((done, total), (expected, 2));
    }
    let Response::FetchedMany(counts) = next(&mut receiver).await else {
        panic!("expected the counts");
    };
    // The providers failed for the first, the second is not in the library.
    assert_eq!(counts.failed, 2);
    assert!(counts.updated.is_empty());

    worker.dispatch(Request::FetchMetadata(BookId(999)));
    let Response::FetchFailed { id, message } = next(&mut receiver).await else {
        panic!("expected a failure");
    };
    assert_eq!(id, BookId(999));
    assert!(!message.is_empty());
}

#[tokio::test]
async fn test_covers_are_drawn_or_missing() {
    let (fixture, library) = Fixture::new("covers");
    let mut png = Vec::new();
    image::DynamicImage::new_rgb8(20, 30)
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let address = serve(vec![
        ("200 OK", png),
        ("404 Not Found", Vec::new()),
        ("200 OK", b"not an image".to_vec()),
    ]);
    // Online, with a cache: the first request prunes it.
    let cache = ResponseCache::new(fixture.dir.join("cache"));
    let options = HttpOptions {
        retries: 0,
        ..HttpOptions::default()
    };
    let client = HttpClient::new(options, Some(cache)).unwrap();
    let (worker, mut receiver) = worker(library, Some(client));

    let url = |name: &str| Some(format!("{address}/{name}.png"));
    assert!(
        cover(
            &worker,
            &mut receiver,
            candidate("openlibrary", url("drawn"))
        )
        .await
    );
    assert!(
        !cover(
            &worker,
            &mut receiver,
            candidate("openlibrary", url("gone"))
        )
        .await
    );
    assert!(
        !cover(
            &worker,
            &mut receiver,
            candidate("openlibrary", url("text"))
        )
        .await
    );
    assert!(!cover(&worker, &mut receiver, candidate("elsewhere", url("drawn"))).await);
    assert!(!cover(&worker, &mut receiver, candidate("openlibrary", None)).await);
}

#[tokio::test]
async fn test_offline_cover_is_missing() {
    let (_fixture, library) = Fixture::new("offline-cover");
    let (worker, mut receiver) = worker(library, Some(offline()));
    let url = Some("https://covers.openlibrary.org/b/id/1-L.jpg".to_owned());
    assert!(!cover(&worker, &mut receiver, candidate("openlibrary", url)).await);
}

#[tokio::test]
async fn test_without_online_access_fetches_fail() {
    let (fixture, library) = Fixture::new("no-online");
    let (worker, mut receiver) = worker(library, None);

    worker.dispatch(Request::FetchMetadata(fixture.id));
    let Response::FetchFailed { id, message } = next(&mut receiver).await else {
        panic!("expected a failure");
    };
    assert_eq!(id, fixture.id);
    assert!(message.contains("unavailable"), "{message}");

    worker.dispatch(Request::FetchMany(vec![fixture.id]));
    let Response::FetchedMany(counts) = next(&mut receiver).await else {
        panic!("expected the counts");
    };
    assert_eq!(counts, FetchCounts::default());
    worker.dispatch(Request::CandidateCover {
        id: fixture.id,
        index: 0,
        candidate: candidate("openlibrary", None),
        size: (8, 4),
    });
    assert!(matches!(next(&mut receiver).await, Response::Failed(_)));
}

#[tokio::test]
async fn test_apply_match_merges_and_reports_the_changes() {
    let (fixture, library) = Fixture::new("apply");
    let (worker, mut receiver) = worker(library, None);
    let metadata = BookMetadata {
        title: Some("Dune".into()),
        publisher: Some("Chilton".into()),
        year: Some(1965),
        ..BookMetadata::default()
    };

    worker.dispatch(Request::ApplyMatch {
        id: fixture.id,
        metadata: Box::new(metadata.clone()),
        cover: None,
    });
    let Response::MatchApplied { id, changed, .. } = next(&mut receiver).await else {
        panic!("expected the match applied");
    };
    assert_eq!(
        (id, changed),
        (fixture.id, FieldSet::PUBLISHER | FieldSet::YEAR)
    );
    // Applied again: nothing left to change.
    worker.dispatch(Request::ApplyMatch {
        id: fixture.id,
        metadata: Box::new(metadata),
        cover: None,
    });
    let Response::MatchApplied { changed, .. } = next(&mut receiver).await else {
        panic!("expected the match applied");
    };
    assert_eq!(changed, FieldSet::EMPTY);
}

/// A PNG cover, as a provider sends it.
fn png() -> Vec<u8> {
    let mut png = Vec::new();
    image::DynamicImage::new_rgb8(20, 30)
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

/// A client asking the network (local servers only here), without retries.
fn online() -> HttpClient {
    let options = HttpOptions {
        retries: 0,
        ..HttpOptions::default()
    };
    HttpClient::new(options, None).unwrap()
}

#[tokio::test]
async fn test_apply_cover_replaces_the_thumbnail() {
    let (fixture, library) = Fixture::new("apply-cover");
    let address = serve(vec![("200 OK", png()), ("404 Not Found", Vec::new())]);
    let (worker, mut receiver) = worker(library, Some(online()));
    let reader = Library::open(&fixture.dir.join("library")).unwrap();
    assert_eq!(reader.cover_path(fixture.id).unwrap(), None);

    let url = |name: &str| Some(format!("{address}/{name}.png"));
    worker.dispatch(Request::ApplyCover {
        id: fixture.id,
        candidate: candidate("openlibrary", url("cover")),
    });
    let Response::CoverApplied { id } = next(&mut receiver).await else {
        panic!("expected the cover applied");
    };
    assert_eq!(id, fixture.id);
    let path = reader.cover_path(fixture.id).unwrap().expect("a thumbnail");
    let thumbnail = image::open(path).unwrap();
    assert_eq!((thumbnail.width(), thumbnail.height()), (20, 30));

    for candidate in [
        candidate("openlibrary", url("gone")),
        candidate("elsewhere", url("cover")),
    ] {
        worker.dispatch(Request::ApplyCover {
            id: fixture.id,
            candidate,
        });
        let Response::Failed(message) = next(&mut receiver).await else {
            panic!("expected a failure");
        };
        assert!(message.starts_with("Cannot apply the cover: "), "{message}");
    }
}

#[tokio::test]
async fn test_apply_match_with_a_cover_keeps_the_metadata_when_the_cover_fails() {
    let (fixture, library) = Fixture::new("match-cover");
    let address = serve(vec![("200 OK", png())]);
    let (worker, mut receiver) = worker(library, Some(online()));
    let metadata = BookMetadata {
        publisher: Some("Chilton".into()),
        ..BookMetadata::default()
    };

    worker.dispatch(Request::ApplyMatch {
        id: fixture.id,
        metadata: Box::new(metadata.clone()),
        cover: Some(candidate("googlebooks", Some(format!("{address}/c.png")))),
    });
    let Response::MatchApplied { id, changed, cover } = next(&mut receiver).await else {
        panic!("expected the match applied");
    };
    assert_eq!((id, changed), (fixture.id, FieldSet::PUBLISHER));
    assert_eq!(cover, Some(Ok(())));

    // The server is gone: the cover fails, the rest is still applied.
    let year = BookMetadata {
        year: Some(1965),
        ..metadata
    };
    worker.dispatch(Request::ApplyMatch {
        id: fixture.id,
        metadata: Box::new(year),
        cover: Some(candidate("googlebooks", None)),
    });
    let Response::MatchApplied { changed, cover, .. } = next(&mut receiver).await else {
        panic!("expected the match applied");
    };
    assert_eq!(changed, FieldSet::YEAR);
    let message = cover.unwrap().unwrap_err();
    assert!(message.contains("no cover"), "{message}");
}

#[tokio::test]
async fn test_covers_need_online_access() {
    let (fixture, library) = Fixture::new("cover-no-online");
    let (worker, mut receiver) = worker(library, None);
    worker.dispatch(Request::ApplyCover {
        id: fixture.id,
        candidate: candidate("openlibrary", None),
    });
    assert!(matches!(next(&mut receiver).await, Response::Failed(_)));
    worker.dispatch(Request::ApplyMatch {
        id: fixture.id,
        metadata: Box::default(),
        cover: Some(candidate("openlibrary", None)),
    });
    assert!(matches!(next(&mut receiver).await, Response::Failed(_)));
}
