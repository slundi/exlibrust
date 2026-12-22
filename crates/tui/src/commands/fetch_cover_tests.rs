//! `fetch-metadata` and covers: a certain match gives its cover to a book
//! without one (scripted providers, no network).

use std::{fs, io::Cursor};

use exlibrust_core::{
    BookId, BookMetadata, BookQuery, Candidate, Cover, Error, ImportOptions, Library, LibraryMode,
    matching::{Lookup, MatchTarget, rank},
};

use super::{
    Status,
    fetch::{FetchOptions, Sources, fetch_metadata},
    fetch_tests::{options, write_epub},
    tests::{Captured, TempDir, write_cbz},
};

/// Hyperion: a certain match with the book's own metadata, whose cover
/// comes from an agreeing candidate. Foundation: a certain match whose
/// cover cannot be downloaded. Saga: a comic, its first page as cover.
struct Covers {
    asked: Vec<String>,
}

impl Sources for Covers {
    fn lookup(&mut self, target: &MatchTarget) -> Lookup {
        let candidate = |provider, cover: Option<&str>| Candidate {
            provider,
            provider_id: "7".into(),
            metadata: BookMetadata {
                title: target.metadata.title.clone(),
                authors: target.metadata.authors.clone(),
                ..BookMetadata::default()
            },
            cover_url: cover.map(str::to_owned),
        };
        let candidates = match target.metadata.title.as_deref() {
            Some("Hyperion") => vec![
                candidate("openlibrary", None),
                candidate("googlebooks", Some("https://covers.example/png")),
            ],
            Some("Foundation") => vec![{
                let mut found = candidate("openlibrary", Some("https://covers.example/down"));
                found.metadata.publisher = Some("Gnome Press".into());
                found
            }],
            _ => vec![candidate("openlibrary", Some("https://covers.example/png"))],
        };
        Lookup {
            ranked: rank(target, candidates),
            failures: Vec::new(),
        }
    }

    fn cover(&mut self, candidate: &Candidate) -> exlibrust_core::Result<Option<Cover>> {
        let url = candidate.cover_url.clone().unwrap_or_default();
        self.asked.push(url.clone());
        if url.ends_with("/down") {
            return Err(Error::Offline(candidate.provider));
        }
        let mut data = Vec::new();
        ::image::DynamicImage::new_rgb8(300, 600)
            .write_to(&mut Cursor::new(&mut data), ::image::ImageFormat::Png)
            .unwrap();
        Ok(Some(Cover {
            media_type: "image/png".into(),
            data,
        }))
    }
}

/// Hyperion, Foundation (EPUBs without a cover) and Saga #1.
fn library(dir: &TempDir) -> (Library, [BookId; 3]) {
    let sources = dir.0.join("sources");
    fs::create_dir_all(&sources).unwrap();
    write_epub(&sources.join("hyperion.epub"), "Hyperion", "Dan Simmons");
    write_epub(
        &sources.join("foundation.epub"),
        "Foundation",
        "Isaac Asimov",
    );
    write_cbz(&sources.join("saga.cbz"), "Saga", 1, "Brian K. Vaughan");
    let mut library = Library::create(&dir.0.join("library"), LibraryMode::Managed).unwrap();
    library
        .import(&[sources], &ImportOptions::default(), &|_| {})
        .unwrap();
    let books = library.books(&BookQuery::default()).unwrap();
    let id = |title: &str| {
        books
            .iter()
            .find(|book| book.title.as_deref() == Some(title))
            .unwrap()
            .id
    };
    let ids = [id("Hyperion"), id("Foundation"), id("Saga #1")];
    (library, ids)
}

fn fetch(
    library: &mut Library,
    ids: &[BookId],
    options: FetchOptions,
    sources: &mut Covers,
) -> (Status, Captured) {
    let mut captured = Captured::default();
    let status = fetch_metadata(library, ids, options, sources, &mut captured.output()).unwrap();
    (status, captured)
}

#[test]
fn test_missing_covers_are_added_from_certain_matches() {
    let dir = TempDir::new("fetch-covers");
    let (mut library, [hyperion, foundation, saga]) = library(&dir);
    assert!(!library.book(hyperion).unwrap().has_cover);
    assert!(library.book(saga).unwrap().has_cover);
    let mut sources = Covers { asked: Vec::new() };

    let dry_run = FetchOptions {
        dry_run: true,
        ..options()
    };
    let (_, captured) = fetch(&mut library, &[hyperion], dry_run, &mut sources);
    let expected = format!("Would update “Hyperion” (ID {hyperion}) from OpenLibrary: cover\n");
    assert!(captured.out().starts_with(&expected), "{}", captured.out());
    assert!(sources.asked.is_empty(), "nothing downloaded in a dry run");
    assert!(!library.book(hyperion).unwrap().has_cover);

    let ids = [hyperion, foundation, saga];
    let (status, captured) = fetch(&mut library, &ids, options(), &mut sources);
    assert_eq!(status, Status::Success, "a cover is not worth a failure");
    let out = captured.out();
    let expected = format!("Updated “Hyperion” (ID {hyperion}) from OpenLibrary: cover\n");
    assert!(out.starts_with(&expected), "{out}");
    let expected = format!("Updated “Foundation” (ID {foundation}) from OpenLibrary: publisher\n");
    assert!(out.contains(&expected), "{out}");
    // Saga keeps its own cover: nothing else to change.
    let expected = format!("“Saga #1” (ID {saga}) is up to date (OpenLibrary)\n");
    assert!(out.contains(&expected), "{out}");
    assert!(out.ends_with("Updated 2 books, 1 up to date.\n"), "{out}");
    assert_eq!(
        captured.err(),
        "Warning: cover from openlibrary: openlibrary: offline, and no cached answer (1 book)\n"
    );
    // The agreeing candidate's cover, shrunk like an imported one.
    assert_eq!(
        sources.asked,
        ["https://covers.example/png", "https://covers.example/down"]
    );
    let path = library.cover_path(hyperion).unwrap().expect("a cover");
    let thumbnail = ::image::open(path).unwrap();
    assert_eq!(thumbnail.height(), 100);
    assert!(!library.book(foundation).unwrap().has_cover);

    // Hyperion has its cover now: up to date, nothing downloaded.
    let (_, captured) = fetch(&mut library, &[hyperion], options(), &mut sources);
    assert!(
        captured.out().contains("is up to date"),
        "{}",
        captured.out()
    );
    assert_eq!(sources.asked.len(), 2);
}

#[test]
fn test_json_lists_the_cover_with_the_changed_fields() {
    let dir = TempDir::new("fetch-covers-json");
    let (mut library, [hyperion, foundation, _]) = library(&dir);
    let json = FetchOptions {
        json: true,
        write: true,
        ..options()
    };
    let mut sources = Covers { asked: Vec::new() };
    let (_, captured) = fetch(&mut library, &[hyperion, foundation], json, &mut sources);
    let out = captured.out();
    assert!(
        out.contains("\"changed\": [\n      \"cover\"\n    ]"),
        "{out}"
    );
    // Only the cover changed: the EPUB is not rewritten.
    assert!(out.contains("\"written\": null"), "{out}");
    assert!(
        out.contains("\"cover from openlibrary: openlibrary: offline, and no cached answer\""),
        "{out}"
    );
}
