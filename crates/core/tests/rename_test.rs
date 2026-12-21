//! File renamer through the public API: the pattern used by imports and
//! edits, dry runs, explicit renames, collisions, referenced files, undo.

mod common;

use std::{fs, path::PathBuf};

use common::{TempDir, image, write_simple_epub, write_zip};
use exlibrust_core::{
    BookId, BookQuery, Error, FieldSet, FileRename, ImportOptions, Library, LibraryMode, Pattern,
    RenameOptions,
};

const DUNE_ISBN: &str = "9780441013593";

/// Two books in `<dir>/sources`: Dune (EPUB with ISBN) and Berserk #1 (CBZ
/// in a series).
fn sources(dir: &TempDir) -> PathBuf {
    let root = dir.join("sources");
    fs::create_dir_all(&root).unwrap();
    write_simple_epub(
        &root.join("dune.epub"),
        "Dune",
        "Frank Herbert",
        Some(DUNE_ISBN),
    );
    write_zip(
        &root.join("berserk 1.cbz"),
        &[
            ("01.png", &image("page")),
            (
                "ComicInfo.xml",
                b"<ComicInfo><Series>Berserk</Series><Number>1</Number>\
                  <Writer>Kentaro Miura</Writer></ComicInfo>",
            ),
        ],
    );
    root
}

fn library(dir: &TempDir, mode: LibraryMode) -> Library {
    let mut library = Library::create(&dir.join("library"), mode).unwrap();
    let options = ImportOptions {
        skip_duplicates: false,
        ..Default::default()
    };
    let report = library.import(&[sources(dir)], &options, &|_| {}).unwrap();
    assert_eq!(report.added.len(), 2, "{report:?}");
    library
}

fn all_ids(library: &Library) -> Vec<BookId> {
    library
        .books(&BookQuery::default())
        .unwrap()
        .iter()
        .map(|book| book.id)
        .collect()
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

fn path_of(library: &Library, id: BookId) -> PathBuf {
    library.book(id).unwrap().files[0].path.clone()
}

/// Path relative to the library folder, `/`-separated.
fn relative(library: &Library, id: BookId) -> String {
    path_of(library, id)
        .strip_prefix(library.root())
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/")
}

#[test]
fn test_import_names_copies_after_the_default_pattern() {
    let dir = TempDir::new();
    let library = library(&dir, LibraryMode::Managed);
    assert_eq!(library.pattern(), &Pattern::default());
    let berserk = book_id(&library, "Berserk #1");
    assert_eq!(
        relative(&library, berserk),
        "Kentaro Miura/Berserk/1 - Berserk #1.cbz"
    );
    assert_eq!(
        relative(&library, book_id(&library, "Dune")),
        "Frank Herbert/Dune.epub"
    );
}

#[test]
fn test_import_collisions_get_a_numbered_suffix() {
    let dir = TempDir::new();
    let mut library = library(&dir, LibraryMode::Managed);
    let other = dir.join("other");
    fs::create_dir_all(&other).unwrap();
    write_simple_epub(&other.join("dune2.epub"), "Dune", "Frank Herbert", None);
    write_simple_epub(
        &other.join("dune3.epub"),
        "Dune",
        "Frank Herbert",
        Some("9780306406157"),
    );
    let options = ImportOptions {
        skip_duplicates: false,
        ..Default::default()
    };
    let added = library.import(&[other], &options, &|_| {}).unwrap().added;
    let names: Vec<String> = added.iter().map(|id| relative(&library, *id)).collect();
    assert_eq!(
        names,
        ["Frank Herbert/Dune (2).epub", "Frank Herbert/Dune (3).epub"]
    );
}

#[test]
fn test_pattern_is_remembered_by_the_library() {
    let dir = TempDir::new();
    let mut library = library(&dir, LibraryMode::Managed);
    let pattern: Pattern = "<title> - <author>[ <ean>]".parse().unwrap();
    library.set_pattern(pattern.clone()).unwrap();
    library.set_pattern(pattern.clone()).unwrap();
    assert_eq!(library.pattern(), &pattern);
    assert!(format!("{library:?}").contains("<ean>"));
    let reopened = Library::open(library.root()).unwrap();
    assert_eq!(reopened.pattern(), &pattern);
}

#[test]
fn test_unreadable_stored_pattern_falls_back_to_the_default() {
    let dir = TempDir::new();
    let root = dir.join("library");
    drop(Library::create(&root, LibraryMode::Managed).unwrap());
    let database = rusqlite::Connection::open(root.join(".exlibrust/library.db")).unwrap();
    database
        .execute(
            "INSERT INTO settings (key, value) VALUES ('pattern', '<title')",
            [],
        )
        .unwrap();
    drop(database);
    assert_eq!(Library::open(&root).unwrap().pattern(), &Pattern::default());
}

#[test]
fn test_dry_run_changes_nothing_and_rename_applies_it() {
    let dir = TempDir::new();
    let mut library = library(&dir, LibraryMode::Managed);
    let dune = book_id(&library, "Dune");
    let berserk = book_id(&library, "Berserk #1");
    let before = (path_of(&library, dune), path_of(&library, berserk));
    library
        .set_pattern("[<saga> ][<number> - ]<title> - <isbn>".parse().unwrap())
        .unwrap();

    let ids = all_ids(&library);
    let plan = library
        .plan_renames(&ids, &RenameOptions::default())
        .unwrap();
    let root = library.root().to_path_buf();
    let mut expected = vec![
        FileRename {
            book: dune,
            from: before.0.clone(),
            to: root.join("Dune - 0441013597.epub"),
        },
        FileRename {
            book: berserk,
            from: before.1.clone(),
            to: root.join("Berserk 1 - Berserk #1 - Unknown.cbz"),
        },
    ];
    expected.sort_by_key(|rename| rename.book);
    assert_eq!(plan, expected, "in book order");
    assert!(before.0.is_file() && before.1.is_file(), "dry run");
    assert_eq!(path_of(&library, dune), before.0);

    let done = library
        .rename_files(&[dune, berserk, dune], &RenameOptions::default())
        .unwrap();
    assert_eq!(done, plan, "same moves, each book once");
    for rename in &done {
        assert!(rename.to.is_file() && !rename.from.exists());
    }
    assert_eq!(path_of(&library, dune), root.join("Dune - 0441013597.epub"));
    assert!(
        !root.join("Frank Herbert").exists() && !root.join("Kentaro Miura").exists(),
        "empty folders removed"
    );
    assert!(
        library
            .plan_renames(&ids, &RenameOptions::default())
            .unwrap()
            .is_empty(),
        "nothing left to rename"
    );
}

#[test]
fn test_rename_never_takes_a_path_already_used() {
    let dir = TempDir::new();
    let mut library = library(&dir, LibraryMode::Managed);
    let dune = book_id(&library, "Dune");
    library
        .set_pattern("<author>/<title>[ (<year>)]".parse().unwrap())
        .unwrap();
    fs::write(
        library.root().join("Kentaro Miura/Berserk #1.cbz"),
        "foreign",
    )
    .unwrap();
    let berserk = book_id(&library, "Berserk #1");
    library
        .rename_files(&all_ids(&library), &RenameOptions::default())
        .unwrap();
    assert_eq!(
        relative(&library, berserk),
        "Kentaro Miura/Berserk #1 (2).cbz",
        "a file on disk is never replaced"
    );
    assert_eq!(relative(&library, dune), "Frank Herbert/Dune.epub");
    assert_eq!(
        fs::read(library.root().join("Kentaro Miura/Berserk #1.cbz")).unwrap(),
        b"foreign"
    );
}

#[test]
fn test_title_less_books_are_not_renamed() {
    let dir = TempDir::new();
    let comic = dir.join("scan_0042.cbz");
    write_zip(&comic, &[("01.png", &image("x"))]);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Managed).unwrap();
    let id = library
        .import(&[comic], &ImportOptions::default(), &|_| {})
        .unwrap()
        .added[0];
    library
        .set_pattern("<publisher>/<title>".parse().unwrap())
        .unwrap();
    assert!(
        library
            .plan_renames(&[id], &RenameOptions::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn test_metadata_edits_follow_the_pattern_and_prune_folders() {
    let dir = TempDir::new();
    let mut library = library(&dir, LibraryMode::Managed);
    let berserk = book_id(&library, "Berserk #1");
    let series_folder = library.root().join("Kentaro Miura/Berserk");
    assert!(series_folder.is_dir());

    let mut metadata = library.book(berserk).unwrap().metadata;
    metadata.series = None;
    metadata.series_index = None;
    metadata.year = Some(1990);
    library
        .set_metadata(berserk, &metadata, FieldSet::SERIES | FieldSet::YEAR)
        .unwrap();
    assert_eq!(
        relative(&library, berserk),
        "Kentaro Miura/Berserk #1 (1990).cbz"
    );
    assert!(!series_folder.exists(), "empty series folder removed");
}

#[test]
fn test_referenced_files_move_only_on_request() {
    let dir = TempDir::new();
    let mut library = library(&dir, LibraryMode::Referenced);
    let dune = book_id(&library, "Dune");
    let original = path_of(&library, dune);
    let ids = all_ids(&library);
    assert!(
        library
            .rename_files(&ids, &RenameOptions::default())
            .unwrap()
            .is_empty(),
        "referenced files stay by default"
    );

    let mut metadata = library.book(dune).unwrap().metadata;
    metadata.title = Some("Dune Messiah".into());
    library
        .set_metadata(dune, &metadata, FieldSet::TITLE)
        .unwrap();
    assert_eq!(path_of(&library, dune), original, "edits never move them");

    let sorted = dir.join("sorted");
    let options = RenameOptions {
        referenced_root: Some(sorted.clone()),
    };
    let done = library.rename_files(&ids, &options).unwrap();
    assert_eq!(done.len(), 2);
    let moved = path_of(&library, dune);
    assert_eq!(moved, sorted.join("Frank Herbert/Dune Messiah.epub"));
    assert!(moved.is_file() && !original.exists());
    assert!(!library.book(dune).unwrap().files[0].managed);
    assert!(
        dir.join("sources").is_dir(),
        "folders outside the chosen root are kept"
    );
}

#[test]
fn test_failed_rename_moves_everything_back() {
    let dir = TempDir::new();
    let mut library = library(&dir, LibraryMode::Managed);
    let dune = book_id(&library, "Dune");
    let berserk = book_id(&library, "Berserk #1");
    let before = (path_of(&library, dune), path_of(&library, berserk));
    library
        .set_pattern("<author>/books/<title>".parse().unwrap())
        .unwrap();
    // Berserk (imported first) moves, then Dune's folder cannot be created.
    assert!(berserk < dune);
    fs::write(library.root().join("Frank Herbert/books"), "in the way").unwrap();

    let result = library.rename_files(&all_ids(&library), &RenameOptions::default());
    assert!(matches!(result, Err(Error::Io(_))), "{result:?}");
    assert_eq!(
        (path_of(&library, dune), path_of(&library, berserk)),
        before,
        "catalogue unchanged"
    );
    assert!(before.0.is_file() && before.1.is_file(), "files moved back");
    assert!(
        !library.root().join("Kentaro Miura/books").exists(),
        "created folders removed"
    );
}

#[test]
fn test_unknown_books_are_reported() {
    let dir = TempDir::new();
    let mut library = Library::create(&dir.join("library"), LibraryMode::Managed).unwrap();
    let options = RenameOptions::default();
    assert!(matches!(
        library.plan_renames(&[BookId(404)], &options),
        Err(Error::BookNotFound(404))
    ));
    assert!(matches!(
        library.rename_files(&[BookId(404)], &options),
        Err(Error::BookNotFound(404))
    ));
    assert!(library.rename_files(&[], &options).unwrap().is_empty());
}
