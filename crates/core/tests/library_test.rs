//! Library behaviour through the public API: import, duplicates, search,
//! sorting, edits with locks, removal, missing files.

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
    slice,
    sync::Mutex,
};

use common::{TempDir, image, png, write_cb7, write_simple_epub, write_zip};
use exlibrust_core::{
    BookFormat, BookId, BookMetadata, BookQuery, DuplicateReason, Error, FieldSet, ImportOptions,
    ImportProgress, ImportReport, ImportStage, Isbn, Library, LibraryMode, MediaKind, RemoveFiles,
    SortKey,
};

const DUNE_ISBN: &str = "9780441013593";

fn comic_info(series: &str, number: u32, writer: &str, manga: bool) -> String {
    let manga = if manga {
        "<Manga>YesAndRightToLeft</Manga>"
    } else {
        ""
    };
    format!(
        "<ComicInfo><Series>{series}</Series><Number>{number}</Number><Writer>{writer}</Writer>{manga}</ComicInfo>"
    )
}

/// A source folder with an EPUB, a manga CBZ, a comic CB7 and noise.
fn sources(dir: &TempDir) -> PathBuf {
    let root = dir.join("sources");
    fs::create_dir_all(root.join("nested/deeper")).unwrap();
    fs::create_dir_all(root.join(".hidden")).unwrap();
    write_simple_epub(
        &root.join("dune.epub"),
        "Dune",
        "Frank Herbert",
        Some(DUNE_ISBN),
    );
    write_zip(
        &root.join("nested/berserk 1.cbz"),
        &[
            ("01.png", &png(40, 60)),
            (
                "ComicInfo.xml",
                comic_info("Berserk", 1, "Kentaro Miura", true).as_bytes(),
            ),
        ],
    );
    write_cb7(
        &root.join("nested/deeper/asterix.cb7"),
        &[
            ("01.jpg", &image("not decodable")),
            (
                "ComicInfo.xml",
                comic_info("Astérix", 2, "René Goscinny", false).as_bytes(),
            ),
        ],
    );
    fs::write(root.join("notes.txt"), "ignored: not a book").unwrap();
    write_simple_epub(&root.join(".hidden/secret.epub"), "Secret", "Nobody", None);
    root
}

fn import(library: &mut Library, inputs: &[PathBuf], options: &ImportOptions) -> ImportReport {
    library.import(inputs, options, &|_| {}).unwrap()
}

fn titles(library: &Library, query: &BookQuery) -> Vec<String> {
    library
        .books(query)
        .unwrap()
        .into_iter()
        .map(|book| book.title.unwrap_or_default())
        .collect()
}

fn search(library: &Library, text: &str) -> Vec<String> {
    titles(
        library,
        &BookQuery {
            search: Some(text.into()),
            ..Default::default()
        },
    )
}

fn book_id(library: &Library, title: &str) -> BookId {
    library
        .books(&BookQuery::default())
        .unwrap()
        .into_iter()
        .find(|book| book.title.as_deref() == Some(title))
        .unwrap()
        .id
}

#[test]
fn test_managed_import_copies_into_layout_and_leaves_originals() {
    let dir = TempDir::new();
    let source = sources(&dir);
    let original = fs::read(source.join("dune.epub")).unwrap();
    let mut library = Library::create(&dir.join("library"), LibraryMode::Managed).unwrap();

    let events = Mutex::new(Vec::<ImportProgress>::new());
    let report = library
        .import(
            slice::from_ref(&source),
            &ImportOptions::default(),
            &|event| events.lock().unwrap().push(event),
        )
        .unwrap();
    assert_eq!(report.added.len(), 3, "{report:?}");
    assert!(report.duplicates.is_empty() && report.failures.is_empty());
    assert_eq!(library.count().unwrap(), 3);

    let events = events.into_inner().unwrap();
    assert_eq!(events.first().unwrap().stage, ImportStage::Scanning);
    assert!(events.contains(&ImportProgress {
        stage: ImportStage::Reading,
        done: 3,
        total: 3
    }));
    assert_eq!(
        *events.last().unwrap(),
        ImportProgress {
            stage: ImportStage::Saving,
            done: 3,
            total: 3
        }
    );

    let dune = library.book(book_id(&library, "Dune")).unwrap();
    let file = &dune.files[0];
    assert!(file.managed);
    assert_eq!(file.format, BookFormat::Epub);
    assert_eq!(file.path, library.root().join("Frank Herbert/Dune.epub"));
    assert_eq!(fs::read(&file.path).unwrap(), original);
    assert_eq!(
        fs::read(source.join("dune.epub")).unwrap(),
        original,
        "original untouched"
    );
    assert_eq!(file.size, original.len() as u64);
    assert_eq!(file.hash.len(), 32);
    assert_eq!(dune.metadata.isbn, Some(Isbn::parse(DUNE_ISBN).unwrap()));
    assert_eq!(dune.media_kind, MediaKind::Book);
    assert!(dune.added_at > 0 && dune.updated_at >= dune.added_at);

    let berserk = library.book(book_id(&library, "Berserk #1")).unwrap();
    assert_eq!(berserk.media_kind, MediaKind::Manga);
    assert_eq!(berserk.metadata.series_index, Some(1.0));
}

#[test]
fn test_in_place_import_into_managed_library_references_originals() {
    let dir = TempDir::new();
    let source = sources(&dir);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Managed).unwrap();
    let in_place = ImportOptions {
        in_place: true,
        ..ImportOptions::default()
    };
    let report = import(&mut library, slice::from_ref(&source), &in_place);
    assert_eq!(report.added.len(), 3, "{report:?}");

    let id = book_id(&library, "Dune");
    let file = library.book(id).unwrap().files[0].clone();
    assert!(!file.managed);
    assert_eq!(file.path, source.join("dune.epub"));
    assert!(
        !library.root().join("Frank Herbert").exists(),
        "nothing copied into the library"
    );

    // Edits never move a referenced file, even in a managed library.
    let mut metadata = library.book(id).unwrap().metadata;
    let before = metadata.clone();
    metadata.title = Some("Dune Messiah".into());
    library
        .set_metadata(id, &metadata, FieldSet::changed(&before, &metadata))
        .unwrap();
    assert_eq!(library.book(id).unwrap().files[0].path, file.path);
    assert!(file.path.is_file());

    // Later imports into the same library still copy by default.
    let other = dir.join("other");
    fs::create_dir_all(&other).unwrap();
    write_simple_epub(&other.join("emma.epub"), "Emma", "Jane Austen", None);
    let report = import(&mut library, &[other], &ImportOptions::default());
    let emma = library.book(report.added[0]).unwrap();
    assert!(emma.files[0].managed);
    assert_eq!(
        emma.files[0].path,
        library.root().join("Jane Austen/Emma.epub")
    );
}

#[test]
fn test_covers_are_cached_as_jpeg_thumbnails() {
    let dir = TempDir::new();
    let source = sources(&dir);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Managed).unwrap();
    let options = ImportOptions {
        thumbnail_height: 30,
        ..Default::default()
    };
    import(&mut library, &[source], &options);

    let dune = book_id(&library, "Dune");
    let cover = library
        .cover_path(dune)
        .unwrap()
        .expect("EPUB has a PNG cover");
    let decoded = ::image::open(&cover).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (20, 30));
    assert!(library.book(dune).unwrap().has_cover);

    let asterix = book_id(&library, "Astérix #2");
    assert_eq!(
        library.cover_path(asterix).unwrap(),
        None,
        "undecodable cover is skipped"
    );
}

#[test]
fn test_duplicates_are_detected_by_hash_isbn_then_title_and_author() {
    let dir = TempDir::new();
    let source = sources(&dir);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Managed).unwrap();
    import(
        &mut library,
        slice::from_ref(&source),
        &ImportOptions::default(),
    );

    let again = import(&mut library, &[source], &ImportOptions::default());
    assert!(again.added.is_empty());
    assert_eq!(again.duplicates.len(), 3);
    assert!(
        again
            .duplicates
            .iter()
            .all(|duplicate| duplicate.reason == DuplicateReason::SameFile)
    );

    let other = dir.join("other");
    fs::create_dir_all(&other).unwrap();
    write_simple_epub(
        &other.join("dune-reprint.epub"),
        "Dune (reprint)",
        "F. Herbert",
        Some(DUNE_ISBN),
    );
    write_simple_epub(&other.join("DUNE.epub"), "DUNE!", "frank herbert", None);
    let report = import(
        &mut library,
        slice::from_ref(&other),
        &ImportOptions::default(),
    );
    let reasons: Vec<DuplicateReason> = report
        .duplicates
        .iter()
        .map(|duplicate| duplicate.reason)
        .collect();
    assert_eq!(
        reasons,
        [
            DuplicateReason::SameTitleAndAuthor,
            DuplicateReason::SameIsbn
        ]
    );
    assert!(
        report
            .duplicates
            .iter()
            .all(|duplicate| duplicate.existing == book_id(&library, "Dune"))
    );

    let options = ImportOptions {
        skip_duplicates: false,
        ..Default::default()
    };
    assert_eq!(import(&mut library, &[other], &options).added.len(), 2);
}

#[test]
fn test_failures_do_not_stop_the_import() {
    let dir = TempDir::new();
    let source = dir.join("broken");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("corrupt.cbz"), b"PK\x03\x04 garbage").unwrap();
    write_simple_epub(&source.join("fine.epub"), "Fine", "Author", None);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();

    let report = import(
        &mut library,
        &[source, dir.join("missing")],
        &ImportOptions::default(),
    );
    assert_eq!(report.added.len(), 1);
    assert_eq!(report.failures.len(), 2);
    assert!(
        report
            .failures
            .iter()
            .any(|failure| matches!(failure.error, Error::Malformed { .. }))
    );
    assert!(
        report
            .failures
            .iter()
            .any(|failure| failure.path.ends_with("missing"))
    );
}

#[test]
fn test_explicit_file_is_imported_whatever_its_extension() {
    let dir = TempDir::new();
    let renamed = dir.join("book.zip");
    write_simple_epub(&renamed, "Renamed", "Author", None);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Managed).unwrap();
    let report = import(&mut library, &[renamed], &ImportOptions::default());
    assert_eq!(report.added.len(), 1);
    let book = library.book(report.added[0]).unwrap();
    assert!(book.files[0].path.ends_with("Author/Renamed.epub"));
}

#[test]
fn test_search_is_prefix_based_and_accent_insensitive() {
    let dir = TempDir::new();
    let source = sources(&dir);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();
    import(&mut library, &[source], &ImportOptions::default());

    assert_eq!(search(&library, "herb"), ["Dune"]);
    assert_eq!(search(&library, "asterix"), ["Astérix #2"]);
    assert_eq!(search(&library, "RENE gosc"), ["Astérix #2"]);
    assert_eq!(search(&library, "miura berserk"), ["Berserk #1"]);
    assert!(
        search(&library, "miura dune").is_empty(),
        "every word must match"
    );
    assert!(
        search(&library, "\"NEAR(").is_empty(),
        "FTS syntax is neutralised"
    );
    assert_eq!(
        search(&library, "   ").len(),
        3,
        "blank search lists everything"
    );
}

#[test]
fn test_sort_keys_and_direction() {
    let dir = TempDir::new();
    let source = dir.join("series");
    fs::create_dir_all(&source).unwrap();
    for (number, writer) in [(10, "Zed"), (2, "Amy"), (1, "Bob")] {
        write_zip(
            &source.join(format!("vol{number}.cbz")),
            &[
                ("01.png", &image("x")),
                (
                    "ComicInfo.xml",
                    comic_info("Saga", number, writer, false).as_bytes(),
                ),
            ],
        );
    }
    write_simple_epub(&source.join("loose.epub"), "Saga #0 extra", "Carl", None);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();
    import(&mut library, &[source], &ImportOptions::default());

    let sorted = |sort, descending| {
        titles(
            &library,
            &BookQuery {
                search: None,
                sort,
                descending,
            },
        )
    };
    assert_eq!(
        sorted(SortKey::Title, false),
        ["Saga #0 extra", "Saga #1", "Saga #2", "Saga #10"]
    );
    assert_eq!(
        sorted(SortKey::Title, true),
        ["Saga #10", "Saga #2", "Saga #1", "Saga #0 extra"]
    );
    assert_eq!(
        sorted(SortKey::Author, false),
        ["Saga #2", "Saga #1", "Saga #0 extra", "Saga #10"]
    );
    assert_eq!(
        sorted(SortKey::Series, false),
        ["Saga #1", "Saga #2", "Saga #10", "Saga #0 extra"]
    );
    assert_eq!(sorted(SortKey::Added, false).len(), 4);

    let summary = &library.books(&BookQuery::default()).unwrap()[1];
    assert_eq!(summary.authors, ["Bob"]);
    assert_eq!(
        (summary.series.as_deref(), summary.series_index),
        (Some("Saga"), Some(1.0))
    );
    assert_eq!(
        (summary.format, summary.media_kind, summary.missing),
        (Some(BookFormat::Cbz), MediaKind::Comic, false)
    );
}

#[test]
fn test_set_metadata_renames_managed_files_and_locks_fields() {
    let dir = TempDir::new();
    let source = sources(&dir);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Managed).unwrap();
    import(&mut library, &[source], &ImportOptions::default());
    let id = book_id(&library, "Dune");
    let old_path = library.book(id).unwrap().files[0].path.clone();

    let mut metadata = library.book(id).unwrap().metadata;
    let before = metadata.clone();
    metadata.title = Some("Dune Messiah".into());
    metadata.authors = vec!["Frank Herbert".into(), "Brian Herbert".into()];
    metadata.tags = vec!["sf".into(), "classic".into()];
    let changed = FieldSet::changed(&before, &metadata);
    library.set_metadata(id, &metadata, changed).unwrap();

    let book = library.book(id).unwrap();
    assert_eq!(book.metadata, metadata, "tags and authors keep their order");
    assert_eq!(
        book.locked,
        FieldSet::TITLE | FieldSet::AUTHORS | FieldSet::TAGS
    );
    let new_path = &book.files[0].path;
    assert!(new_path.ends_with("Frank Herbert/Dune Messiah.epub"));
    assert!(new_path.is_file());
    assert!(!old_path.exists());
    assert!(
        old_path.parent().unwrap().exists(),
        "author folder still used"
    );
    assert_eq!(search(&library, "messiah"), ["Dune Messiah"]);
    assert_eq!(search(&library, "brian"), ["Dune Messiah"]);
}

#[test]
fn test_merge_metadata_skips_locked_and_empty_fields() {
    let dir = TempDir::new();
    let source = sources(&dir);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();
    import(&mut library, &[source], &ImportOptions::default());
    let id = book_id(&library, "Dune");
    library.set_locked(id, FieldSet::TITLE).unwrap();

    let incoming = BookMetadata {
        title: Some("Dune (Online)".into()),
        synopsis: Some("Spice.".into()),
        series: Some("Dune Chronicles".into()),
        series_index: Some(1.0),
        tags: vec!["Science Fiction".into()],
        ..Default::default()
    };
    let changed = library.merge_metadata(id, &incoming).unwrap();
    assert_eq!(
        changed,
        FieldSet::SYNOPSIS | FieldSet::SERIES | FieldSet::TAGS
    );

    let book = library.book(id).unwrap();
    assert_eq!(book.metadata.title.as_deref(), Some("Dune"), "locked");
    assert_eq!(
        book.metadata.authors,
        ["Frank Herbert"],
        "empty incoming kept current"
    );
    assert_eq!(book.metadata.synopsis.as_deref(), Some("Spice."));
    assert_eq!(book.metadata.series.as_deref(), Some("Dune Chronicles"));
    assert_eq!(
        library.merge_metadata(id, &incoming).unwrap(),
        FieldSet::EMPTY,
        "idempotent"
    );
}

#[test]
fn test_remove_keeps_or_deletes_files() {
    let dir = TempDir::new();
    let source = sources(&dir);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Managed).unwrap();
    import(&mut library, &[source], &ImportOptions::default());

    let dune = library.book(book_id(&library, "Dune")).unwrap();
    library.remove(dune.id, RemoveFiles::Delete).unwrap();
    assert!(!dune.files[0].path.exists());
    assert!(
        !library.root().join("Frank Herbert").exists(),
        "empty author folder removed"
    );
    assert!(matches!(library.book(dune.id), Err(Error::BookNotFound(_))));
    assert!(search(&library, "dune").is_empty());

    let berserk = library.book(book_id(&library, "Berserk #1")).unwrap();
    library.remove(berserk.id, RemoveFiles::Keep).unwrap();
    assert!(berserk.files[0].path.exists());
    assert_eq!(library.count().unwrap(), 1);
}

#[test]
fn test_referenced_library_tracks_missing_and_moved_files() {
    let dir = TempDir::new();
    let source = sources(&dir);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();
    import(
        &mut library,
        slice::from_ref(&source),
        &ImportOptions::default(),
    );

    let dune = library.book(book_id(&library, "Dune")).unwrap();
    assert!(!dune.files[0].managed);
    assert_eq!(
        dune.files[0].path,
        fs::canonicalize(source.join("dune.epub")).unwrap()
    );
    assert!(
        !library.root().join("Frank Herbert").exists(),
        "nothing copied"
    );

    let moved = dir.join("moved");
    fs::create_dir_all(&moved).unwrap();
    fs::rename(source.join("dune.epub"), moved.join("renamed.epub")).unwrap();
    let check = library.check_files().unwrap();
    assert_eq!(check.missing, [(dune.id, dune.files[0].path.clone())]);
    assert!(
        library
            .books(&BookQuery::default())
            .unwrap()
            .iter()
            .any(|book| book.missing)
    );

    assert!(
        library
            .relocate_missing(slice::from_ref(&source))
            .unwrap()
            .is_empty()
    );
    let relinked = library
        .relocate_missing(&[dir.join("moved"), source])
        .unwrap();
    let new_path = fs::canonicalize(moved.join("renamed.epub")).unwrap();
    assert_eq!(relinked, [(dune.id, new_path.clone())]);
    let book = library.book(dune.id).unwrap();
    assert_eq!(
        (book.files[0].path.clone(), book.files[0].missing),
        (new_path, false)
    );
    assert!(
        library.relocate_missing(&[]).unwrap().is_empty(),
        "nothing missing any more"
    );

    let check = library.check_files().unwrap();
    assert!(check.missing.is_empty() && check.restored.is_empty());
}

#[test]
fn test_check_files_reports_restored_files() {
    let dir = TempDir::new();
    let source = sources(&dir);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();
    import(
        &mut library,
        slice::from_ref(&source),
        &ImportOptions::default(),
    );
    let parked = dir.join("parked.epub");
    fs::rename(source.join("dune.epub"), &parked).unwrap();
    assert_eq!(library.check_files().unwrap().missing.len(), 1);
    fs::rename(&parked, source.join("dune.epub")).unwrap();
    let check = library.check_files().unwrap();
    assert_eq!(check.restored.len(), 1);
    assert!(check.missing.is_empty());
}

#[test]
fn test_open_create_and_errors() {
    let dir = TempDir::new();
    let root = dir.join("library");
    assert!(matches!(Library::open(&root), Err(Error::NotALibrary(_))));
    let library = Library::create(&root, LibraryMode::Referenced).unwrap();
    assert_eq!(library.mode(), LibraryMode::Referenced);
    assert!(format!("{library:?}").contains("Referenced"));
    drop(library);

    assert!(matches!(
        Library::create(&root, LibraryMode::Managed),
        Err(Error::LibraryExists(_))
    ));
    let reopened = Library::open_or_create(&root, LibraryMode::Managed).unwrap();
    assert_eq!(
        reopened.mode(),
        LibraryMode::Referenced,
        "mode is fixed at creation"
    );
    assert_eq!(reopened.root(), fs::canonicalize(&root).unwrap());

    let missing = BookId(999);
    let mut reopened = reopened;
    assert!(matches!(
        reopened.book(missing),
        Err(Error::BookNotFound(999))
    ));
    assert!(matches!(
        reopened.cover_path(missing),
        Err(Error::BookNotFound(999))
    ));
    assert!(matches!(
        reopened.set_locked(missing, FieldSet::ALL),
        Err(Error::BookNotFound(999))
    ));
    assert!(matches!(
        reopened.set_metadata(missing, &BookMetadata::default(), FieldSet::EMPTY),
        Err(Error::BookNotFound(999))
    ));
    assert!(matches!(
        reopened.remove(missing, RemoveFiles::Keep),
        Err(Error::BookNotFound(999))
    ));
    drop(reopened);

    let fresh = Library::open_or_create(&dir.join("fresh"), LibraryMode::Managed).unwrap();
    assert_eq!(fresh.mode(), LibraryMode::Managed);
}

#[test]
fn test_newer_schema_is_refused() {
    let dir = TempDir::new();
    let root = dir.join("library");
    drop(Library::create(&root, LibraryMode::Managed).unwrap());
    let database = rusqlite::Connection::open(root.join(".exlibrust/library.db")).unwrap();
    database.pragma_update(None, "user_version", 99).unwrap();
    drop(database);
    assert!(matches!(
        Library::open(&root),
        Err(Error::UnsupportedSchema { found: 99, .. })
    ));
}

#[test]
fn test_title_less_books_keep_their_managed_name() {
    let dir = TempDir::new();
    let comic = dir.join("scan_0042.cbz");
    write_zip(&comic, &[("01.png", &image("x"))]);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Managed).unwrap();
    let id = import(&mut library, &[comic], &ImportOptions::default()).added[0];
    let path = library.book(id).unwrap().files[0].path.clone();
    assert!(path.ends_with("Unknown/scan_0042.cbz"));

    let tagged = BookMetadata {
        tags: vec!["scan".into()],
        ..Default::default()
    };
    library.set_metadata(id, &tagged, FieldSet::EMPTY).unwrap();
    assert_eq!(library.book(id).unwrap().files[0].path, path);
    assert!(Path::new(&path).is_file());
}

#[test]
fn test_summaries_carry_the_language() {
    let dir = TempDir::new();
    let source = sources(&dir);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();
    import(&mut library, &[source], &ImportOptions::default());
    let summaries = library.books(&BookQuery::default()).unwrap();
    let dune = summaries
        .iter()
        .find(|book| book.title.as_deref() == Some("Dune"))
        .unwrap();
    assert_eq!(dune.language.as_deref(), Some("en"));
    let berserk = summaries
        .iter()
        .find(|book| book.title.as_deref() == Some("Berserk #1"))
        .unwrap();
    assert_eq!(berserk.language, None, "ComicInfo without LanguageISO");
}

#[test]
fn test_year_is_imported_merged_and_locked() {
    let dir = TempDir::new();
    let source = dir.join("dated.epub");
    let metadata = r#"
    <dc:identifier id="uid">urn:uuid:dated</dc:identifier>
    <dc:title>Dated</dc:title>
    <dc:date>1969-05-01</dc:date>"#;
    common::write_epub(&source, &common::opf("3.0", metadata, ""), &[]);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();
    import(&mut library, &[source], &ImportOptions::default());
    let id = book_id(&library, "Dated");
    assert_eq!(library.book(id).unwrap().metadata.year, Some(1969));

    let incoming = BookMetadata {
        year: Some(1970),
        ..Default::default()
    };
    assert_eq!(
        library.merge_metadata(id, &incoming).unwrap(),
        FieldSet::YEAR
    );
    assert_eq!(library.book(id).unwrap().metadata.year, Some(1970));
    assert_eq!(
        library
            .merge_metadata(id, &BookMetadata::default())
            .unwrap(),
        FieldSet::EMPTY,
        "an empty year never clears the current one"
    );

    let mut edited = library.book(id).unwrap().metadata;
    edited.year = Some(1965);
    library.set_metadata(id, &edited, FieldSet::YEAR).unwrap();
    let book = library.book(id).unwrap();
    assert_eq!(book.metadata.year, Some(1965));
    assert!(book.locked.contains(FieldSet::YEAR));
    let incoming = BookMetadata {
        year: Some(2000),
        ..Default::default()
    };
    assert_eq!(
        library.merge_metadata(id, &incoming).unwrap(),
        FieldSet::EMPTY,
        "locked"
    );
    assert_eq!(library.book(id).unwrap().metadata.year, Some(1965));
}
