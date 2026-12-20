//! Reading progress and bookmarks through the public API.

mod common;

use common::{TempDir, write_simple_epub};
use exlibrust_core::{
    BookId, BookQuery, Error, ImportOptions, Library, LibraryMode, Position, RemoveFiles,
};

fn library_with_book(dir: &TempDir) -> (Library, BookId) {
    let source = dir.join("dune.epub");
    write_simple_epub(&source, "Dune", "Frank Herbert", None);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();
    library
        .import(&[source], &ImportOptions::default(), &|_| {})
        .unwrap();
    let id = library.books(&BookQuery::default()).unwrap()[0].id;
    (library, id)
}

const PLACE: Position = Position {
    chapter: 3,
    offset: 17,
};

#[test]
fn test_progress_round_trip_and_overwrite() {
    let dir = TempDir::new();
    let (library, id) = library_with_book(&dir);
    assert_eq!(library.progress(id).unwrap(), None);

    library.set_progress(id, Position::default(), 0.1).unwrap();
    library.set_progress(id, PLACE, 1.7).unwrap();
    let progress = library.progress(id).unwrap().unwrap();
    assert_eq!(progress.position, PLACE);
    assert!((progress.fraction - 1.0).abs() < f32::EPSILON, "clamped");
    assert!(progress.updated_at > 0);

    library.set_progress(id, PLACE, f32::NAN).unwrap();
    assert!(library.progress(id).unwrap().unwrap().fraction.abs() < f32::EPSILON);
}

#[test]
fn test_progress_survives_reopening() {
    let dir = TempDir::new();
    let (library, id) = library_with_book(&dir);
    library.set_progress(id, PLACE, 0.5).unwrap();
    drop(library);
    let library = Library::open(&dir.join("library")).unwrap();
    assert_eq!(library.progress(id).unwrap().unwrap().position, PLACE);
}

#[test]
fn test_bookmarks_are_listed_in_reading_order_and_removable() {
    let dir = TempDir::new();
    let (library, id) = library_with_book(&dir);
    let late = library.add_bookmark(id, PLACE, "late").unwrap();
    let early = library
        .add_bookmark(
            id,
            Position {
                chapter: 0,
                offset: 4,
            },
            "early",
        )
        .unwrap();
    let labels: Vec<String> = library
        .bookmarks(id)
        .unwrap()
        .into_iter()
        .map(|bookmark| bookmark.label)
        .collect();
    assert_eq!(labels, ["early", "late"]);

    assert!(library.remove_bookmark(early).unwrap());
    assert!(!library.remove_bookmark(early).unwrap(), "already removed");
    let remaining = library.bookmarks(id).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!((remaining[0].id, remaining[0].position), (late, PLACE));
}

#[test]
fn test_unknown_book_is_an_error() {
    let dir = TempDir::new();
    let (library, _) = library_with_book(&dir);
    let unknown = BookId(999);
    assert!(matches!(
        library.set_progress(unknown, PLACE, 0.5),
        Err(Error::BookNotFound(999))
    ));
    assert!(matches!(
        library.add_bookmark(unknown, PLACE, "x"),
        Err(Error::BookNotFound(999))
    ));
    assert!(library.bookmarks(unknown).unwrap().is_empty());
}

#[test]
fn test_removing_a_book_removes_its_reading_state() {
    let dir = TempDir::new();
    let (mut library, id) = library_with_book(&dir);
    library.set_progress(id, PLACE, 0.5).unwrap();
    library.add_bookmark(id, PLACE, "mark").unwrap();
    library.remove(id, RemoveFiles::Keep).unwrap();
    assert_eq!(library.progress(id).unwrap(), None);
    assert!(library.bookmarks(id).unwrap().is_empty());
}

#[test]
fn test_version_one_library_is_upgraded() {
    let dir = TempDir::new();
    let root = dir.join("library");
    let (library, id) = library_with_book(&dir);
    drop(library);
    let database = rusqlite::Connection::open(root.join(".exlibrust/library.db")).unwrap();
    database
        .execute_batch(
            "DROP TABLE bookmarks; DROP TABLE reading_progress; PRAGMA user_version = 1;",
        )
        .unwrap();
    drop(database);

    let library = Library::open(&root).unwrap();
    library.set_progress(id, PLACE, 0.5).unwrap();
    assert_eq!(library.progress(id).unwrap().unwrap().position, PLACE);
}
