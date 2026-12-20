//! Writing library metadata back into EPUB files, through the public API:
//! the file reads back with the edited metadata, everything else is intact,
//! and the catalogue follows the new size and hash.

mod common;

use std::{fs, io::Read, path::Path};

use common::{TempDir, image, opf, png, write_epub, write_zip};
use exlibrust_core::{
    BookId, BookMetadata, BookQuery, BookRecord, EpubRecord, Error, FieldSet, ImportOptions, Isbn,
    Library, LibraryMode, Limits, RemoveFiles, write_epub_metadata,
};

/// An EPUB 3 with metadata to replace and parts to keep.
fn write_book(path: &Path) {
    let metadata = r##"<dc:identifier id="uid">urn:uuid:write-back</dc:identifier>
    <dc:title>Old title</dc:title>
    <dc:creator id="a1">Old Author</dc:creator>
    <meta refines="#a1" property="role" scheme="marc:relators">aut</meta>
    <dc:creator id="t1">Tina Translator</dc:creator>
    <meta refines="#t1" property="role" scheme="marc:relators">trl</meta>
    <dc:language>fr</dc:language>
    <dc:subject>old</dc:subject>
    <meta property="dcterms:modified">2020-01-01T00:00:00Z</meta>"##;
    let manifest =
        r#"<item id="cover" href="cover.png" media-type="image/png" properties="cover-image"/>"#;
    write_epub(
        path,
        &opf("3.0", metadata, manifest),
        &[("cover.png", &png(30, 40))],
    );
}

fn edited() -> BookMetadata {
    BookMetadata {
        title: Some("New & improved".into()),
        authors: vec!["Ann Author".into(), "Bob Writer".into()],
        synopsis: Some("A <b>bold</b> story.".into()),
        isbn: Some(Isbn::parse("9780306406157").unwrap()),
        language: Some("en".into()),
        publisher: Some("Small Press".into()),
        series: Some("Saga".into()),
        series_index: Some(2.0),
        tags: vec!["fantasy".into(), "adventure".into()],
        year: Some(2003),
    }
}

fn entries(path: &Path) -> Vec<(String, bool, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut file = archive.by_index(index).unwrap();
            let mut data = Vec::new();
            file.read_to_end(&mut data).unwrap();
            (
                file.name().unwrap().into_owned(),
                file.compression() == zip::CompressionMethod::Stored,
                data,
            )
        })
        .collect()
}

fn library_with_book(dir: &TempDir, mode: LibraryMode) -> (Library, BookId) {
    let source = dir.join("book.epub");
    write_book(&source);
    let mut library = Library::create(&dir.join("library"), mode).unwrap();
    let report = library
        .import(&[source], &ImportOptions::default(), &|_| {})
        .unwrap();
    (library, report.added[0])
}

#[test]
fn test_edited_metadata_reads_back_from_the_file() {
    for mode in [LibraryMode::Managed, LibraryMode::Referenced] {
        let dir = TempDir::new();
        let (mut library, id) = library_with_book(&dir, mode);
        library
            .set_metadata(id, &edited(), FieldSet::TITLE)
            .unwrap();
        let before = library.book(id).unwrap().files[0].clone();
        let original = entries(&before.path);

        let path = library
            .write_metadata_to_file(id, Limits::default())
            .unwrap();
        assert_eq!(path, before.path, "{mode:?}");
        if mode == LibraryMode::Referenced {
            assert_eq!(path, dir.join("book.epub"), "the original file is updated");
        }
        let record = EpubRecord::open(&path).unwrap();
        assert_eq!(record.metadata().unwrap(), edited(), "{mode:?}");
        assert!(record.cover().unwrap().is_some(), "cover kept");

        let rewritten = entries(&path);
        assert_eq!(rewritten.len(), original.len());
        assert_eq!(rewritten[0].0, "mimetype");
        assert!(rewritten[0].1, "mimetype stays first and stored");
        for (old, new) in original.iter().zip(&rewritten) {
            assert_eq!(old.0, new.0, "same order");
            if old.0 != "OEBPS/content.opf" {
                assert_eq!(old.2, new.2, "{} copied as is", old.0);
            }
        }
        let package = String::from_utf8(rewritten[2].2.clone()).unwrap();
        assert!(package.contains("Tina Translator") && package.contains(">trl<"));
        assert!(package.contains("urn:uuid:write-back") && !package.contains("2020-01-01"));

        let after = library.book(id).unwrap().files[0].clone();
        assert_eq!(after.size, fs::metadata(&path).unwrap().len());
        assert_ne!(
            after.hash, before.hash,
            "the catalogue follows the new content"
        );
        assert!(!after.missing);
        assert_eq!(
            library.book(id).unwrap().metadata,
            edited(),
            "library unchanged"
        );
        assert!(
            !dir.join("library")
                .read_dir()
                .unwrap()
                .flatten()
                .any(|entry| entry.file_name().to_string_lossy().ends_with("-part")),
            "no temporary file left"
        );
    }
}

#[test]
fn test_writing_twice_is_stable_and_imports_find_the_same_book() {
    let dir = TempDir::new();
    let (mut library, id) = library_with_book(&dir, LibraryMode::Referenced);
    library
        .set_metadata(id, &edited(), FieldSet::default())
        .unwrap();
    let path = library
        .write_metadata_to_file(id, Limits::default())
        .unwrap();
    let first = entries(&path);
    library
        .write_metadata_to_file(id, Limits::default())
        .unwrap();
    let second = entries(&path);
    let package = |entries: &[(String, bool, Vec<u8>)]| {
        String::from_utf8(entries[2].2.clone())
            .unwrap()
            .lines()
            .filter(|line| !line.contains("dcterms:modified"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(package(&first), package(&second));

    let report = library
        .import(&[path], &ImportOptions::default(), &|_| {})
        .unwrap();
    assert!(
        report.added.is_empty() && report.duplicates.len() == 1,
        "{report:?}"
    );
}

#[test]
fn test_only_existing_epub_files_can_be_written() {
    let dir = TempDir::new();
    let comic = dir.join("comic.cbz");
    write_zip(&comic, &[("01.png", &image("page"))]);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();
    library
        .import(
            std::slice::from_ref(&comic),
            &ImportOptions::default(),
            &|_| {},
        )
        .unwrap();
    let comic_id = library.books(&BookQuery::default()).unwrap()[0].id;
    assert!(matches!(
        library.write_metadata_to_file(comic_id, Limits::default()),
        Err(Error::MetadataNotWritable(path)) if path == comic
    ));
    assert!(matches!(
        library.write_metadata_to_file(BookId(404), Limits::default()),
        Err(Error::BookNotFound(404))
    ));

    let other = TempDir::new();
    let (mut library, id) = library_with_book(&other, LibraryMode::Referenced);
    let path = library.book(id).unwrap().files[0].path.clone();
    fs::remove_file(&path).unwrap();
    assert!(matches!(
        library.write_metadata_to_file(id, Limits::default()),
        Err(Error::Io(_))
    ));
    library.remove(id, RemoveFiles::Keep).unwrap();
}

#[test]
fn test_broken_files_are_left_untouched() {
    let dir = TempDir::new();
    let path = dir.join("broken.epub");
    write_epub(&path, "<package><metadata>", &[]);
    let before = fs::read(&path).unwrap();
    assert!(write_epub_metadata(&path, &edited(), Limits::default()).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);

    let small = Limits {
        max_entries: 2,
        ..Limits::default()
    };
    let book = dir.join("book.epub");
    write_book(&book);
    assert!(matches!(
        write_epub_metadata(&book, &edited(), small),
        Err(Error::LimitExceeded { .. })
    ));
    assert_eq!(
        fs::read_dir(dir.join("")).unwrap().count(),
        2,
        "no temporary file"
    );
}
