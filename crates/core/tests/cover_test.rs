//! Cover thumbnails replaced through the public API ([`Library::set_cover`]).

mod common;

use std::fs;

use common::{TempDir, image, png, write_simple_epub, write_zip};
use exlibrust_core::{
    BookId, BookMetadata, BookQuery, Error, FieldSet, ImportOptions, Library, LibraryMode,
};

/// A library with an EPUB (with a cover) and a comic whose page cannot be
/// decoded (no cover).
fn library(dir: &TempDir) -> (Library, BookId, BookId) {
    let sources = dir.join("sources");
    fs::create_dir_all(&sources).unwrap();
    write_simple_epub(&sources.join("dune.epub"), "Dune", "Frank Herbert", None);
    write_zip(
        &sources.join("asterix.cbz"),
        &[
            ("01.jpg", &image("not decodable")),
            (
                "ComicInfo.xml",
                b"<ComicInfo><Series>Asterix</Series><Number>2</Number></ComicInfo>",
            ),
        ],
    );
    let mut library = Library::create(&dir.join("library"), LibraryMode::Managed).unwrap();
    let report = library
        .import(&[sources], &ImportOptions::default(), &|_| {})
        .unwrap();
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    let books = library.books(&BookQuery::default()).unwrap();
    let id = |series: bool| {
        books
            .iter()
            .find(|book| book.series.is_some() == series)
            .unwrap()
            .id
    };
    (library, id(false), id(true))
}

#[test]
fn test_set_cover_replaces_or_adds_the_thumbnail() {
    let dir = TempDir::new();
    let (mut library, dune, asterix) = library(&dir);

    let old = fs::read(library.cover_path(dune).unwrap().unwrap()).unwrap();
    library.set_cover(dune, &png(300, 600), 100).unwrap();
    let path = library.cover_path(dune).unwrap().unwrap();
    let new = fs::read(&path).unwrap();
    assert_ne!(old, new);
    let decoded = ::image::load_from_memory(&new).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (50, 100));
    assert!(
        image::guess_format(&new).is_ok_and(|format| format == image::ImageFormat::Jpeg),
        "stored as JPEG"
    );
    assert!(!path.with_extension("jpg.part").exists());

    assert_eq!(library.cover_path(asterix).unwrap(), None);
    library.set_cover(asterix, &png(20, 30), 100).unwrap();
    assert!(library.book(asterix).unwrap().has_cover);
    let decoded = ::image::open(library.cover_path(asterix).unwrap().unwrap()).unwrap();
    assert_eq!(
        (decoded.width(), decoded.height()),
        (20, 30),
        "never upscaled"
    );
}

#[test]
fn test_set_cover_refuses_unknown_books_and_non_images() {
    let dir = TempDir::new();
    let (mut library, dune, asterix) = library(&dir);
    assert!(matches!(
        library.set_cover(BookId(999), &png(2, 2), 100),
        Err(Error::BookNotFound(999))
    ));
    let before = fs::read(library.cover_path(dune).unwrap().unwrap()).unwrap();
    assert!(matches!(
        library.set_cover(dune, b"<html>", 100),
        Err(Error::Image(_))
    ));
    let after = fs::read(library.cover_path(dune).unwrap().unwrap()).unwrap();
    assert_eq!(before, after, "the old thumbnail is kept");
    assert!(library.set_cover(asterix, b"", 100).is_err());
    assert!(!library.book(asterix).unwrap().has_cover);
}

#[test]
fn test_apply_match_merges_metadata_then_adds_the_cover() {
    let dir = TempDir::new();
    let (mut library, _, asterix) = library(&dir);
    let incoming = BookMetadata {
        publisher: Some("Dargaud".into()),
        year: Some(1961),
        ..Default::default()
    };
    let applied = library
        .apply_match(asterix, &incoming, Some(&png(20, 30)), 100)
        .unwrap();
    assert_eq!(applied.changed, FieldSet::PUBLISHER | FieldSet::YEAR);
    assert!(applied.cover_added());
    assert!(!applied.is_unchanged());
    let book = library.book(asterix).unwrap();
    assert_eq!(book.metadata.publisher.as_deref(), Some("Dargaud"));
    assert!(book.has_cover);

    // Applied again: nothing new, no cover given.
    let again = library.apply_match(asterix, &incoming, None, 100).unwrap();
    assert!(again.cover.is_none());
    assert!(again.is_unchanged());
}

#[test]
fn test_apply_match_keeps_the_metadata_when_the_cover_fails() {
    let dir = TempDir::new();
    let (mut library, dune, asterix) = library(&dir);
    library.set_locked(dune, FieldSet::PUBLISHER).unwrap();
    let incoming = BookMetadata {
        publisher: Some("Ace".into()),
        language: Some("fr".into()),
        ..Default::default()
    };
    let applied = library
        .apply_match(dune, &incoming, Some(b"<html>"), 100)
        .unwrap();
    assert_eq!(applied.changed, FieldSet::LANGUAGE, "locked fields kept");
    assert!(matches!(applied.cover, Some(Err(Error::Image(_)))));
    assert!(!applied.cover_added());
    assert_eq!(
        library.book(dune).unwrap().metadata.language.as_deref(),
        Some("fr")
    );

    // A cover that fails changes nothing on a book without one.
    let failed = library
        .apply_match(asterix, &BookMetadata::default(), Some(b""), 100)
        .unwrap();
    assert!(failed.is_unchanged());
    assert!(!library.book(asterix).unwrap().has_cover);

    assert!(matches!(
        library.apply_match(BookId(999), &incoming, None, 100),
        Err(Error::BookNotFound(999))
    ));
}
