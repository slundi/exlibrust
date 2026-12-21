//! Duplicate finder through the public API: grouping and confidence, copy
//! quality, dismissed pairs, folder checks and merges.

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
};

use common::{TempDir, image, opf, png, write_epub, write_simple_epub, write_zip};
use exlibrust_core::{
    BookFormat, BookId, BookQuery, Confidence, DuplicateReason, Error, FieldSet, ImportOptions,
    Isbn, Library, LibraryMode, Limits, MergeOthers, Position, QualityReason, RemoveFiles,
};

const PLACE: Position = Position {
    chapter: 0,
    offset: 3,
};

/// Imports one file, duplicates allowed (identical files are still skipped).
fn import(library: &mut Library, path: &Path) -> BookId {
    let options = ImportOptions {
        skip_duplicates: false,
        ..Default::default()
    };
    let report = library
        .import(&[path.to_path_buf()], &options, &|_| {})
        .unwrap();
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    report.added[0]
}

/// An EPUB 2 "Dune" without cover, with a publisher and a synopsis.
fn write_dune2(path: &Path, language: &str) {
    let metadata = format!(
        r#"<dc:identifier id="uid">urn:uuid:dune-{language}</dc:identifier>
        <dc:title>Dune</dc:title><dc:creator>Frank Herbert</dc:creator>
        <dc:language>{language}</dc:language><dc:publisher>Chilton</dc:publisher>
        <dc:description>Spice.</dc:description>"#
    );
    write_epub(path, &opf("2.0", &metadata, ""), &[]);
}

/// A comic volume with real PNG pages of the given size.
fn write_volume(path: &Path, number: u32, pages: usize, size: (u32, u32)) {
    let info = format!(
        "<ComicInfo><Title>Berserk</Title><Writer>Kentaro Miura</Writer>\
         <Series>Berserk</Series><Number>{number}</Number></ComicInfo>"
    );
    let page = png(size.0, size.1);
    let names: Vec<String> = (1..=pages).map(|index| format!("{index:02}.png")).collect();
    let mut entries: Vec<(&str, &[u8])> = names
        .iter()
        .map(|name| (name.as_str(), page.as_slice()))
        .collect();
    entries.push(("ComicInfo.xml", info.as_bytes()));
    write_zip(path, &entries);
}

struct Fixture {
    _dir: TempDir,
    sources: PathBuf,
    library: Library,
    /// EPUB 3 "Dune" with a cover.
    dune3: BookId,
    /// EPUB 2 "Dune" (en-US) with publisher and synopsis.
    dune2: BookId,
    /// French "Dune": a translation.
    french: BookId,
    /// Berserk volumes 1 and 2.
    volumes: [BookId; 2],
}

fn fixture(mode: LibraryMode) -> Fixture {
    let dir = TempDir::new();
    let sources = dir.join("sources");
    fs::create_dir_all(&sources).unwrap();
    write_simple_epub(&sources.join("dune3.epub"), "Dune", "Frank Herbert", None);
    write_dune2(&sources.join("dune2.epub"), "en-US");
    write_dune2(&sources.join("french.epub"), "fr");
    write_volume(&sources.join("berserk1.cbz"), 1, 3, (40, 60));
    write_volume(&sources.join("berserk2.cbz"), 2, 3, (40, 60));

    let mut library = Library::create(&dir.join("library"), mode).unwrap();
    let dune3 = import(&mut library, &sources.join("dune3.epub"));
    let dune2 = import(&mut library, &sources.join("dune2.epub"));
    let french = import(&mut library, &sources.join("french.epub"));
    let volumes = [
        import(&mut library, &sources.join("berserk1.cbz")),
        import(&mut library, &sources.join("berserk2.cbz")),
    ];
    Fixture {
        _dir: dir,
        sources,
        library,
        dune3,
        dune2,
        french,
        volumes,
    }
}

fn ids(library: &Library) -> Vec<Vec<BookId>> {
    library
        .find_duplicates(Limits::DEFAULT, &|_, _| {})
        .unwrap()
        .iter()
        .map(|group| {
            let mut ids: Vec<BookId> = group.copies.iter().map(|copy| copy.book.id).collect();
            ids.sort_unstable();
            ids
        })
        .collect()
}

fn isbn(value: &str) -> Option<Isbn> {
    Some(Isbn::parse(value).unwrap())
}

fn database(library: &Library) -> rusqlite::Connection {
    rusqlite::Connection::open(library.root().join(".exlibrust/library.db")).unwrap()
}

#[test]
fn test_same_metadata_is_grouped_but_not_translations_or_volumes() {
    let fixture = fixture(LibraryMode::Managed);
    let groups = fixture
        .library
        .find_duplicates(Limits::DEFAULT, &|_, _| {})
        .unwrap();
    assert_eq!(groups.len(), 1, "{groups:#?}");
    let group = &groups[0];
    assert_eq!(group.confidence, Confidence::SameMetadata);
    assert_eq!(
        group.recommended(),
        Some(fixture.dune3),
        "EPUB 3 with a cover"
    );
    let ids: Vec<BookId> = group.copies.iter().map(|copy| copy.book.id).collect();
    assert_eq!(ids, [fixture.dune3, fixture.dune2]);
    assert!(!ids.contains(&fixture.french));

    let best = &group.copies[0].quality;
    assert!(best.reasons.contains(&QualityReason::Cover {
        width: 60,
        height: 90
    }));
    assert!(best.reasons.contains(&QualityReason::Format {
        format: BookFormat::Epub,
        epub_version: Some(3)
    }));
    let other = &group.copies[1].quality;
    assert!(other.reasons.contains(&QualityReason::NoCover));
    assert!(
        other
            .reasons
            .contains(&QualityReason::TableOfContents { entries: 0 })
    );
    assert!(other.reasons.contains(&QualityReason::Metadata {
        filled: 5,
        locked: 0
    }));
    assert!(best.score > other.score);
}

#[test]
fn test_shared_isbn_groups_and_conflicting_volumes_lower_confidence() {
    let mut fixture = fixture(LibraryMode::Referenced);
    for id in fixture.volumes {
        let mut metadata = fixture.library.book(id).unwrap().metadata;
        metadata.isbn = isbn("9781593070205");
        fixture
            .library
            .set_metadata(id, &metadata, FieldSet::ISBN)
            .unwrap();
    }
    let groups = fixture
        .library
        .find_duplicates(Limits::DEFAULT, &|_, _| {})
        .unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].confidence, Confidence::SameMetadata);
    let comics = &groups[1];
    assert_eq!(comics.confidence, Confidence::Doubtful, "volumes 1 and 2");
    assert_eq!(comics.copies[0].pages, Some(3));
    assert!(
        comics.copies[0]
            .quality
            .reasons
            .contains(&QualityReason::PageResolution {
                width: 40,
                height: 60
            })
    );

    // Same ISBN on two different titles: grouped by ISBN alone.
    for id in [fixture.dune3, fixture.french] {
        let mut metadata = fixture.library.book(id).unwrap().metadata;
        metadata.isbn = isbn("9780441013593");
        fixture
            .library
            .set_metadata(id, &metadata, FieldSet::ISBN)
            .unwrap();
    }
    let groups = fixture
        .library
        .find_duplicates(Limits::DEFAULT, &|_, _| {})
        .unwrap();
    assert_eq!(groups[0].confidence, Confidence::SameMetadata);
    let mut dune: Vec<BookId> = groups[0].copies.iter().map(|copy| copy.book.id).collect();
    dune.sort_unstable();
    assert_eq!(dune, [fixture.dune3, fixture.dune2, fixture.french]);
}

#[test]
fn test_identical_files_are_exact_copies() {
    let fixture = fixture(LibraryMode::Referenced);
    database(&fixture.library)
        .execute(
            "UPDATE files SET hash = (SELECT hash FROM files WHERE book_id = ?1) WHERE book_id = ?2",
            [fixture.volumes[0].0, fixture.volumes[1].0],
        )
        .unwrap();
    let groups = fixture
        .library
        .find_duplicates(Limits::DEFAULT, &|_, _| {})
        .unwrap();
    assert_eq!(
        groups[0].confidence,
        Confidence::ExactCopy,
        "strongest first"
    );
    assert_eq!(groups[0].copies.len(), 2);
    assert_eq!(groups[1].confidence, Confidence::SameMetadata);
}

#[test]
fn test_dismissed_pairs_are_not_shown_again_until_undismissed() {
    let mut fixture = fixture(LibraryMode::Referenced);
    let pair = [fixture.dune2, fixture.dune3];
    assert_eq!(fixture.library.dismiss_duplicates(&pair).unwrap(), 1);
    assert_eq!(fixture.library.dismiss_duplicates(&pair).unwrap(), 0);
    assert!(ids(&fixture.library).is_empty());
    assert!(matches!(
        fixture
            .library
            .dismiss_duplicates(&[fixture.dune3, BookId(404)]),
        Err(Error::BookNotFound(404))
    ));
    assert_eq!(fixture.library.undismiss_duplicates(&pair).unwrap(), 1);
    assert_eq!(ids(&fixture.library), [vec![fixture.dune3, fixture.dune2]]);
}

#[test]
fn test_missing_files_rate_lowest() {
    let fixture = fixture(LibraryMode::Managed);
    let path = fixture.library.book(fixture.dune3).unwrap().files[0]
        .path
        .clone();
    fs::remove_file(path).unwrap();
    let groups = fixture
        .library
        .find_duplicates(Limits::DEFAULT, &|_, _| {})
        .unwrap();
    assert_eq!(groups[0].recommended(), Some(fixture.dune2));
    let missing = &groups[0].copies[1];
    assert_eq!(missing.book.id, fixture.dune3);
    assert!(
        missing
            .quality
            .reasons
            .contains(&QualityReason::MissingFile)
    );
}

#[test]
fn test_existing_copies_hash_only_matching_sizes() {
    let fixture = fixture(LibraryMode::Managed);
    let folder = fixture.sources.join("usb");
    fs::create_dir_all(&folder).unwrap();
    fs::copy(
        fixture.sources.join("berserk1.cbz"),
        folder.join("copy.cbz"),
    )
    .unwrap();
    write_zip(&folder.join("new.cbz"), &[("01.png", &image("new"))]);
    fs::write(folder.join("notes.txt"), "not a book").unwrap();

    let check = fixture
        .library
        .existing_copies(&[folder.clone(), fixture.sources.join("absent")])
        .unwrap();
    assert_eq!(check.copies.len(), 1);
    assert_eq!(check.copies[0].existing, fixture.volumes[0]);
    assert!(check.copies[0].path.ends_with("copy.cbz"));
    assert_eq!(check.new.len(), 1);
    assert!(check.new[0].ends_with("new.cbz"));
    assert_eq!(check.failures.len(), 1, "the absent folder");
}

#[test]
fn test_merge_plan_changes_nothing_then_merge_moves_everything() {
    let mut fixture = fixture(LibraryMode::Managed);
    let (keep, other) = (fixture.dune3, fixture.dune2);
    let library = &mut fixture.library;
    library.set_progress(other, PLACE, 0.4).unwrap();
    library.add_bookmark(other, PLACE, "spice").unwrap();
    let mut edited = library.book(other).unwrap().metadata;
    edited.publisher = Some("Chilton Books".into());
    library
        .set_metadata(other, &edited, FieldSet::PUBLISHER)
        .unwrap();
    database(library)
        .execute(
            "INSERT INTO device_copies (device, book_id, path, source_hash, settings, size, sent_at)
             VALUES ('kobo', ?1, 'Dune.epub', 'x', '', 1, 0)",
            [other.0],
        )
        .unwrap();
    let other_file = library.book(other).unwrap().files[0].path.clone();

    let action = MergeOthers::Remove(RemoveFiles::Delete);
    let plan = library
        .plan_merge(keep, &[other, keep, other], action)
        .unwrap();
    assert_eq!(plan.removed, [other]);
    assert_eq!(plan.filled, FieldSet::PUBLISHER | FieldSet::SYNOPSIS);
    assert_eq!(plan.metadata.publisher.as_deref(), Some("Chilton Books"));
    assert_eq!(plan.progress_from, Some(other));
    assert_eq!(plan.bookmarks, 1);
    assert_eq!(plan.devices, ["kobo"]);
    assert_eq!(plan.cover_from, None, "the kept book has its own cover");
    assert_eq!(plan.deleted, std::slice::from_ref(&other_file));
    assert!(plan.renamed.is_empty());
    // Dry run: nothing changed.
    assert!(library.book(other).is_ok());
    assert!(library.progress(keep).unwrap().is_none());
    assert!(other_file.is_file());

    let merged = library.merge_books(keep, &[other], action).unwrap();
    assert_eq!(merged, plan);
    assert!(matches!(library.book(other), Err(Error::BookNotFound(_))));
    assert!(!other_file.exists());
    let book = library.book(keep).unwrap();
    assert_eq!(book.metadata.synopsis.as_deref(), Some("Spice."));
    assert_eq!(
        book.locked,
        FieldSet::PUBLISHER,
        "the edited field stays locked"
    );
    assert_eq!(library.progress(keep).unwrap().unwrap().position, PLACE);
    assert_eq!(library.bookmarks(keep).unwrap().len(), 1);
    assert_eq!(library.device_copies("kobo").unwrap()[0].book_id, keep);
    assert_eq!(library.count().unwrap(), 4);
    let found = library
        .books(&BookQuery {
            search: Some("spice".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        found.len(),
        2,
        "kept Dune (synopsis filled) and the French one"
    );
}

#[test]
fn test_merge_attaches_other_formats_and_renames_them() {
    let dir = TempDir::new();
    let sources = dir.join("sources");
    fs::create_dir_all(&sources).unwrap();
    write_simple_epub(&sources.join("dune.epub"), "Dune", "Frank Herbert", None);
    let info =
        "<ComicInfo><Title>Dune, the comic</Title><Writer>Frank Herbert</Writer></ComicInfo>";
    write_zip(
        &sources.join("dune.cbz"),
        &[("01.png", &png(10, 10)), ("ComicInfo.xml", info.as_bytes())],
    );
    write_dune2(&sources.join("dune2.epub"), "en");
    let mut library = Library::create(&dir.join("library"), LibraryMode::Managed).unwrap();
    let epub = import(&mut library, &sources.join("dune.epub"));
    let comic = import(&mut library, &sources.join("dune.cbz"));
    let second = import(&mut library, &sources.join("dune2.epub"));

    assert!(matches!(
        library.merge_books(epub, &[second], MergeOthers::Attach),
        Err(Error::FormatConflict { format: "epub", .. })
    ));
    assert!(library.book(second).is_ok(), "nothing changed");

    let plan = library
        .merge_books(epub, &[comic], MergeOthers::Attach)
        .unwrap();
    let target = library.root().join("Frank Herbert/Dune.cbz");
    assert_eq!(plan.renamed.len(), 1);
    assert_eq!(plan.renamed[0].to, target);
    let files = library.book(epub).unwrap().files;
    assert_eq!(files.len(), 2);
    assert_eq!(files[1].path, target);
    assert!(target.is_file());
    assert!(matches!(library.book(comic), Err(Error::BookNotFound(_))));
}

#[test]
fn test_merge_moves_the_cover_and_keeps_files_when_asked() {
    let mut fixture = fixture(LibraryMode::Referenced);
    let (keep, other) = (fixture.dune2, fixture.dune3);
    let library = &mut fixture.library;
    assert!(library.cover_path(keep).unwrap().is_none());
    let other_file = library.book(other).unwrap().files[0].path.clone();
    let plan = library
        .merge_books(keep, &[other], MergeOthers::Remove(RemoveFiles::Keep))
        .unwrap();
    assert_eq!(plan.cover_from, Some(other));
    assert!(plan.deleted.is_empty());
    assert!(other_file.is_file());
    assert!(library.cover_path(keep).unwrap().unwrap().is_file());

    // Nothing to merge: no change.
    let plan = library
        .merge_books(keep, &[keep], MergeOthers::Attach)
        .unwrap();
    assert!(plan.removed.is_empty() && plan.filled.is_empty());
    assert_eq!(library.book(keep).unwrap().metadata, plan.metadata);
}

#[test]
fn test_check_import_predicts_the_import_without_changing_anything() {
    let mut fixture = fixture(LibraryMode::Managed);
    let folder = fixture.sources.join("incoming");
    fs::create_dir_all(&folder).unwrap();
    fs::copy(
        fixture.sources.join("berserk1.cbz"),
        folder.join("berserk-copy.cbz"),
    )
    .unwrap();
    let isbn = Some("9780553293357");
    write_simple_epub(
        &folder.join("a-foundation.epub"),
        "Foundation",
        "Isaac Asimov",
        isbn,
    );
    write_simple_epub(
        &folder.join("b-fondation.epub"),
        "Fondation",
        "Isaac Asimov",
        isbn,
    );
    fs::copy(folder.join("a-foundation.epub"), folder.join("c-copy.epub")).unwrap();
    write_simple_epub(
        &folder.join("dune-again.epub"),
        "DUNE",
        "Frank Herbert",
        None,
    );
    fs::write(folder.join("broken.epub"), "not a zip").unwrap();
    fs::write(folder.join("notes.txt"), "not a book").unwrap();
    let inputs = [folder.clone()];
    let books_before = fixture.library.books(&BookQuery::default()).unwrap().len();

    let check = fixture
        .library
        .check_import(&inputs, &ImportOptions::default(), &|_| {})
        .unwrap();
    let names = |paths: Vec<&PathBuf>| -> Vec<String> {
        paths
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    };
    assert_eq!(names(check.new.iter().collect()), ["a-foundation.epub"]);
    let duplicates: Vec<(String, BookId, DuplicateReason)> = check
        .duplicates
        .iter()
        .map(|duplicate| {
            (
                names(vec![&duplicate.path]).remove(0),
                duplicate.existing,
                duplicate.reason,
            )
        })
        .collect();
    assert_eq!(duplicates.len(), 2, "{duplicates:?}");
    assert_eq!(
        duplicates[0],
        (
            "berserk-copy.cbz".to_owned(),
            fixture.volumes[0],
            DuplicateReason::SameFile
        )
    );
    assert_eq!(duplicates[1].0, "dune-again.epub");
    assert_eq!(duplicates[1].2, DuplicateReason::SameTitleAndAuthor);
    assert!([fixture.dune3, fixture.dune2, fixture.french].contains(&duplicates[1].1));
    let repeated: Vec<(String, String, DuplicateReason)> = check
        .repeated
        .iter()
        .map(|repeated| {
            let mut pair = names(vec![&repeated.path, &repeated.first]);
            (pair.remove(0), pair.remove(0), repeated.reason)
        })
        .collect();
    assert_eq!(
        repeated,
        [
            (
                "b-fondation.epub".to_owned(),
                "a-foundation.epub".to_owned(),
                DuplicateReason::SameIsbn
            ),
            (
                "c-copy.epub".to_owned(),
                "a-foundation.epub".to_owned(),
                DuplicateReason::SameFile
            ),
        ]
    );
    assert_eq!(
        names(check.failures.iter().map(|failure| &failure.path).collect()),
        ["broken.epub"]
    );

    let relaxed = ImportOptions {
        skip_duplicates: false,
        ..ImportOptions::default()
    };
    let loose = fixture
        .library
        .check_import(&inputs, &relaxed, &|_| {})
        .unwrap();
    assert_eq!(
        names(loose.new.iter().collect()),
        ["a-foundation.epub", "b-fondation.epub", "dune-again.epub"],
        "only identical files are skipped"
    );
    assert_eq!((loose.duplicates.len(), loose.repeated.len()), (1, 1));
    assert_eq!(
        fixture.library.books(&BookQuery::default()).unwrap().len(),
        books_before,
        "nothing imported"
    );

    let report = fixture
        .library
        .import(&inputs, &ImportOptions::default(), &|_| {})
        .unwrap();
    assert_eq!(report.added.len(), check.new.len());
    assert_eq!(
        report.duplicates.len(),
        check.duplicates.len() + check.repeated.len()
    );
    assert_eq!(report.failures.len(), check.failures.len());
}
