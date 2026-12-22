//! `fetch-metadata` tests: provider answers scripted per book (no network),
//! on a temporary library of EPUBs and a comic.

use std::{fs, io::Write, path::Path};

use exlibrust_core::{
    BookId, BookMetadata, BookQuery, BookRecord, Candidate, Config, Cover, Error, FieldSet,
    ImportOptions, Library, LibraryMode, Limits,
    matching::{Lookup, MatchTarget, rank},
};
use zip::{ZipWriter, write::SimpleFileOptions};

use super::{
    Status,
    fetch::{FetchOptions, Sources, fetch_metadata},
    run, select,
    tests::{Captured, TempDir, write_cbz},
};
use crate::cli::{Command, Selection};

const CONTAINER: &str = r#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
const CHAPTER: &str =
    r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><p>Text.</p></body></html>"#;

pub(super) fn write_epub(path: &Path, title: &str, author: &str) {
    let package = format!(
        r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="uid">urn:uuid:{title}</dc:identifier><dc:title>{title}</dc:title><dc:creator>{author}</dc:creator><dc:language>en</dc:language></metadata><manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c"/></spine></package>"#
    );
    let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
    for (name, content) in [
        ("mimetype", "application/epub+zip"),
        ("META-INF/container.xml", CONTAINER),
        ("content.opf", package.as_str()),
        ("c.xhtml", CHAPTER),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

/// Ids of the library's books by title.
struct Books {
    dune: BookId,
    vagabond: BookId,
    obscure: BookId,
    broken: BookId,
    saga: BookId,
}

/// A managed library: four EPUBs and the comic Saga #1.
fn library(dir: &TempDir) -> (Library, Books) {
    library_with_mode(dir, LibraryMode::Managed)
}

/// [`library`] in `mode`.
fn library_with_mode(dir: &TempDir, mode: LibraryMode) -> (Library, Books) {
    let sources = dir.0.join("sources");
    fs::create_dir_all(&sources).unwrap();
    for (file, title, author) in [
        ("dune.epub", "Dune", "Frank Herbert"),
        ("vagabond.epub", "Vagabond", "Takehiko Inoue"),
        ("obscure.epub", "Obscure", "Nobody"),
        ("broken.epub", "Broken", "Somebody"),
    ] {
        write_epub(&sources.join(file), title, author);
    }
    write_cbz(&sources.join("saga.cbz"), "Saga", 1, "Brian K. Vaughan");
    let mut library = Library::create(&dir.0.join("library"), mode).unwrap();
    let report = library
        .import(&[sources], &ImportOptions::default(), &|_| {})
        .unwrap();
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    let books = library.books(&BookQuery::default()).unwrap();
    let id = |name: &str| {
        books
            .iter()
            .find(|book| {
                book.title.as_deref() == Some(name) || book.series.as_deref() == Some(name)
            })
            .unwrap()
            .id
    };
    let ids = Books {
        dune: id("Dune"),
        vagabond: id("Vagabond"),
        obscure: id("Obscure"),
        broken: id("Broken"),
        saga: id("Saga #1"),
    };
    (library, ids)
}

fn candidate(provider: &'static str, metadata: BookMetadata) -> Candidate {
    Candidate {
        provider,
        provider_id: "42".into(),
        metadata,
        cover_url: None,
    }
}

/// The scripted providers: a certain match for Dune (one provider down)
/// and Saga, weak candidates for Vagabond, nothing for Obscure, every
/// provider down for Broken.
fn find(target: &MatchTarget) -> Lookup {
    let title = target.metadata.title.as_deref();
    let series = target.metadata.series.as_deref();
    let (candidates, failures) = match (title, series) {
        (Some("Dune"), _) => (
            vec![candidate(
                "openlibrary",
                BookMetadata {
                    title: Some("Dune".into()),
                    authors: vec!["Frank Herbert".into()],
                    publisher: Some("Chilton".into()),
                    year: Some(1965),
                    synopsis: Some("<p>Desert <b>planet</b>.</p>".into()),
                    ..BookMetadata::default()
                },
            )],
            vec![Error::Offline("googlebooks")],
        ),
        (_, Some("Saga")) => (
            vec![candidate(
                "comicvine",
                BookMetadata {
                    title: Some("Saga".into()),
                    authors: vec!["Brian K. Vaughan".into()],
                    publisher: Some("Image".into()),
                    ..BookMetadata::default()
                },
            )],
            Vec::new(),
        ),
        (Some("Vagabond"), _) => (
            vec![
                candidate(
                    "mangadex",
                    BookMetadata {
                        title: Some("Vagabond Kids".into()),
                        authors: vec!["Someone Else".into()],
                        year: Some(1999),
                        ..BookMetadata::default()
                    },
                ),
                candidate(
                    "jikan",
                    BookMetadata {
                        series: Some("Vagrant".into()),
                        ..BookMetadata::default()
                    },
                ),
            ],
            Vec::new(),
        ),
        (Some("Broken"), _) => (
            Vec::new(),
            vec![Error::Offline("openlibrary"), Error::Offline("googlebooks")],
        ),
        _ => (Vec::new(), Vec::new()),
    };
    Lookup {
        ranked: rank(target, candidates),
        failures,
    }
}

pub(super) fn options() -> FetchOptions {
    FetchOptions {
        dry_run: false,
        write: false,
        json: false,
        limits: Limits::default(),
        thumbnail_height: 100,
    }
}

/// [`find`] for the candidates; covers by URL: `…/png` is an image,
/// `…/down` fails, anything else has no cover.
#[derive(Default)]
struct Scripted {
    covers_asked: usize,
}

impl Sources for Scripted {
    fn lookup(&mut self, target: &MatchTarget) -> Lookup {
        find(target)
    }

    fn cover(&mut self, candidate: &Candidate) -> exlibrust_core::Result<Option<Cover>> {
        self.covers_asked += 1;
        let url = candidate.cover_url.as_deref().unwrap_or_default();
        if url.ends_with("/down") {
            return Err(Error::Offline(candidate.provider));
        }
        let mut data = Vec::new();
        ::image::DynamicImage::new_rgb8(40, 60)
            .write_to(
                &mut std::io::Cursor::new(&mut data),
                ::image::ImageFormat::Png,
            )
            .unwrap();
        Ok(url.ends_with("/png").then(|| Cover {
            media_type: "image/png".to_owned(),
            data,
        }))
    }
}

fn fetch(library: &mut Library, ids: &[BookId], options: FetchOptions) -> (Status, Captured) {
    fetch_with(library, ids, options, &mut Scripted::default())
}

fn fetch_with(
    library: &mut Library,
    ids: &[BookId],
    options: FetchOptions,
    sources: &mut Scripted,
) -> (Status, Captured) {
    let mut captured = Captured::default();
    let status = fetch_metadata(library, ids, options, sources, &mut captured.output()).unwrap();
    (status, captured)
}

#[test]
fn test_certain_matches_are_applied_and_written() {
    let dir = TempDir::new("fetch-apply");
    let (mut library, books) = library(&dir);
    let write = FetchOptions {
        write: true,
        ..options()
    };
    let (status, captured) = fetch(&mut library, &[books.dune, books.saga], write);
    assert_eq!(status, Status::Success, "{}", captured.err());
    let out = captured.out();
    let dune = format!(
        "Updated “Dune” (ID {}) from OpenLibrary: publisher, year, synopsis\n",
        books.dune
    );
    assert!(out.starts_with(&dune), "{out}");
    let saga = format!(
        "Updated “Saga #1” (ID {}) from Comic Vine: publisher\n",
        books.saga
    );
    assert!(out.contains(&saga), "{out}");
    assert!(out.ends_with("Updated 2 books.\n"), "{out}");
    assert_eq!(
        captured.err(),
        "Warning: googlebooks: offline, and no cached answer (1 book)\n"
    );

    let book = library.book(books.dune).unwrap();
    assert_eq!(book.metadata.publisher.as_deref(), Some("Chilton"));
    assert_eq!(book.metadata.synopsis.as_deref(), Some("Desert planet."));
    // The EPUB was rewritten; the comic is left alone.
    let path = &book.files[0].path;
    assert!(
        out.contains(&format!("  written into {}\n", path.display())),
        "{out}"
    );
    let record = exlibrust_core::open(path).unwrap();
    assert_eq!(
        record.metadata().unwrap().publisher.as_deref(),
        Some("Chilton")
    );
    assert_eq!(out.matches("written into").count(), 1, "{out}");

    let (status, captured) = fetch(&mut library, &[books.dune], options());
    assert_eq!(status, Status::Success);
    assert_eq!(
        captured.out(),
        format!(
            "“Dune” (ID {}) is up to date (OpenLibrary)\nUpdated 0 books, 1 up to date.\n",
            books.dune
        )
    );
}

#[test]
fn test_dry_run_and_locked_fields_change_nothing() {
    let dir = TempDir::new("fetch-dry");
    let (mut library, books) = library(&dir);
    library.set_locked(books.dune, FieldSet::PUBLISHER).unwrap();
    let dry_run = FetchOptions {
        dry_run: true,
        write: true,
        ..options()
    };
    let (status, captured) = fetch(&mut library, &[books.dune], dry_run);
    assert_eq!(status, Status::Success);
    assert_eq!(
        captured.out(),
        format!(
            "Would update “Dune” (ID {}) from OpenLibrary: year, synopsis\nWould update 1 book.\n",
            books.dune
        )
    );
    let book = library.book(books.dune).unwrap();
    assert_eq!(book.metadata.year, None);
    assert_eq!(book.metadata.synopsis, None);

    let (_, captured) = fetch(&mut library, &[books.dune], options());
    assert!(
        captured.out().contains(": year, synopsis\n"),
        "{}",
        captured.out()
    );
    assert_eq!(library.book(books.dune).unwrap().metadata.publisher, None);
}

#[test]
fn test_unsure_missing_and_failed_books_are_reported() {
    let dir = TempDir::new("fetch-others");
    let (mut library, books) = library(&dir);
    // A book without an ISBN, a title or a series.
    let mut empty = library.book(books.obscure).unwrap().metadata;
    empty.title = None;
    library
        .set_metadata(books.obscure, &empty, FieldSet::EMPTY)
        .unwrap();
    let ids = [books.vagabond, books.obscure, books.broken, BookId(999)];
    let (status, captured) = fetch(&mut library, &ids, options());
    assert_eq!(status, Status::PartialFailure);

    let out = captured.out();
    let expected = format!(
        "No certain match for “Vagabond” (ID {}); best candidates:\n",
        books.vagabond
    );
    assert!(out.starts_with(&expected), "{out}");
    assert!(
        out.contains("% Vagabond Kids (1999), Someone Else — MangaDex\n"),
        "{out}"
    );
    assert!(out.contains("% Vagrant — MyAnimeList\n"), "{out}");
    let expected = format!(
        "Nothing to search for “Untitled” (ID {}): no ISBN, title or series\n",
        books.obscure
    );
    assert!(out.contains(&expected), "{out}");
    assert!(
        out.ends_with(
            "Updated 0 books, 1 without a certain match (choose with f in exlibrust), 1 not found, 2 failed.\n"
        ),
        "{out}"
    );
    let err = captured.err();
    let expected = format!(
        "Failed “Broken” (ID {}): openlibrary: offline, and no cached answer; googlebooks: offline, and no cached answer\n",
        books.broken
    );
    assert!(err.contains(&expected), "{err}");
    assert!(err.contains("Failed book 999: "), "{err}");
    // Failures of every provider are the book's error, not warnings.
    assert!(!err.contains("Warning"), "{err}");
}

#[test]
fn test_nothing_found_is_not_a_failure() {
    let dir = TempDir::new("fetch-none");
    let (mut library, books) = library(&dir);
    library
        .set_metadata(
            books.obscure,
            &BookMetadata {
                title: Some("Obscure".into()),
                ..BookMetadata::default()
            },
            FieldSet::EMPTY,
        )
        .unwrap();
    let (status, captured) = fetch(&mut library, &[books.obscure], options());
    assert_eq!(status, Status::Success);
    assert_eq!(
        captured.out(),
        format!(
            "Nothing found for “Obscure” (ID {})\nUpdated 0 books, 1 not found.\n",
            books.obscure
        )
    );
}

#[test]
fn test_json_report_has_every_field() {
    let dir = TempDir::new("fetch-json");
    let (mut library, books) = library(&dir);
    let json = FetchOptions {
        json: true,
        ..options()
    };
    let ids = [books.dune, books.vagabond, books.broken];
    let (status, captured) = fetch(&mut library, &ids, json);
    assert_eq!(status, Status::PartialFailure);
    let out = captured.out();
    assert!(out.starts_with('['), "{out}");
    for expected in [
        format!("\"id\": {}", books.dune.0),
        "\"outcome\": \"updated\"".to_owned(),
        "\"provider\": \"openlibrary\"".to_owned(),
        "\"changed\": [\n      \"publisher\",\n      \"year\",\n      \"synopsis\"\n    ]"
            .to_owned(),
        "\"written\": null".to_owned(),
        "\"warnings\": [\n      \"googlebooks: offline, and no cached answer\"\n    ]".to_owned(),
        "\"outcome\": \"unsure\"".to_owned(),
        "\"provider_id\": \"42\"".to_owned(),
        "\"title\": \"Vagabond Kids\"".to_owned(),
        "\"year\": 1999".to_owned(),
        "\"outcome\": \"failed\"".to_owned(),
        "\"error\": \"openlibrary: offline".to_owned(),
    ] {
        assert!(out.contains(&expected), "{expected} in {out}");
    }
    assert!(out.contains("\"score\": 0."), "{out}");
    // Nothing but JSON on standard output, nothing on standard error.
    assert!(!out.contains("Updated"), "{out}");
    assert_eq!(captured.err(), "");

    let dry_run = FetchOptions {
        dry_run: true,
        ..json
    };
    let (_, captured) = fetch(&mut library, &[books.saga], dry_run);
    assert!(captured.out().contains("\"outcome\": \"would_update\""));
    let (_, captured) = fetch(&mut library, &[], json);
    assert_eq!(captured.out(), "[]\n");
}

#[test]
fn test_a_failed_write_is_reported() {
    let dir = TempDir::new("fetch-write");
    // Referenced: the metadata changes without moving the (missing) file.
    let (mut library, books) = library_with_mode(&dir, LibraryMode::Referenced);
    let path = library.book(books.dune).unwrap().files[0].path.clone();
    fs::remove_file(&path).unwrap();
    let write = FetchOptions {
        write: true,
        ..options()
    };
    let (status, captured) = fetch(&mut library, &[books.dune], write);
    assert_eq!(status, Status::PartialFailure);
    assert!(
        captured.out().starts_with("Updated “Dune”"),
        "{}\n{}",
        captured.out(),
        captured.err()
    );
    assert!(captured.out().ends_with("Updated 1 book, 1 failed.\n"));
    let expected = format!("Failed to write “Dune” (ID {}): ", books.dune);
    assert!(captured.err().contains(&expected), "{}", captured.err());

    let json = FetchOptions {
        json: true,
        ..write
    };
    library
        .set_metadata(
            books.dune,
            &BookMetadata {
                title: Some("Dune".into()),
                authors: vec!["Frank Herbert".into()],
                ..BookMetadata::default()
            },
            FieldSet::EMPTY,
        )
        .unwrap();
    let (_, captured) = fetch(&mut library, &[books.dune], json);
    assert!(
        captured.out().contains("\"error\": \""),
        "{}",
        captured.out()
    );
}

#[test]
fn test_no_book_selected() {
    let dir = TempDir::new("fetch-empty");
    let (mut library, _) = library(&dir);
    let (status, captured) = fetch(&mut library, &[], options());
    assert_eq!(status, Status::Success);
    assert_eq!(captured.out(), "No book.\n");
}

#[test]
fn test_select_ids_search_or_all() {
    let dir = TempDir::new("fetch-select");
    let (library, books) = library(&dir);
    assert_eq!(
        select(&library, Selection::Ids(vec![BookId(9), books.dune])).unwrap(),
        [BookId(9), books.dune]
    );
    assert_eq!(
        select(&library, Selection::Search("dune".into())).unwrap(),
        [books.dune]
    );
    assert_eq!(select(&library, Selection::All).unwrap().len(), 5);
}

#[test]
fn test_run_fetches_with_the_configuration() {
    let dir = TempDir::new("fetch-run");
    let mut config = Config::new().unwrap();
    config.library_path = dir.0.join("library");
    // Offline: no request leaves the machine, and the cache is not pruned.
    config.online.offline = true;
    let command = |books| Command::FetchMetadata {
        books,
        dry_run: false,
        write: false,
        json: false,
    };
    let mut captured = Captured::default();
    let error = run(command(Selection::All), &config, &mut captured.output()).unwrap_err();
    assert!(error.to_string().starts_with("no library in "), "{error}");

    let _library = library(&dir);
    let status = run(
        command(Selection::Search("no such words".into())),
        &config,
        &mut captured.output(),
    )
    .unwrap();
    assert_eq!(status, Status::Success);
    assert_eq!(captured.out(), "No book.\n");
    let status = run(
        command(Selection::Ids(vec![BookId(999)])),
        &config,
        &mut captured.output(),
    )
    .unwrap();
    assert_eq!(status, Status::PartialFailure);
    assert!(
        captured.err().starts_with("Failed book 999: "),
        "{}",
        captured.err()
    );
}
