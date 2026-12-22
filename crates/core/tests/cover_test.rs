//! Cover thumbnails replaced through the public API ([`Library::set_cover`]).

mod common;

use std::fs;

use common::{TempDir, image, png, write_simple_epub, write_zip};
use exlibrust_core::{BookId, BookQuery, Error, ImportOptions, Library, LibraryMode};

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
