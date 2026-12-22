//! Library::sync_folder: a referenced library kept in step with its folder.

mod common;

use std::{fs, path::Path, sync::Mutex};

use common::{TempDir, write_simple_epub};
use exlibrust_core::{
    BookQuery, ImportOptions, ImportProgress, ImportStage, Library, LibraryMode, SyncReport,
};

fn sync(library: &mut Library) -> SyncReport {
    library
        .sync_folder(&ImportOptions::default(), &|_| {})
        .unwrap()
}

fn titles(library: &Library) -> Vec<String> {
    let mut titles: Vec<String> = library
        .books(&BookQuery::default())
        .unwrap()
        .into_iter()
        .map(|book| book.title.unwrap_or_default())
        .collect();
    titles.sort();
    titles
}

/// A referenced library whose folder already holds two books.
fn folder_library(folder: &Path) -> Library {
    fs::create_dir_all(folder.join("series")).unwrap();
    write_simple_epub(&folder.join("dune.epub"), "Dune", "Frank Herbert", None);
    write_simple_epub(
        &folder.join("series/emma.epub"),
        "Emma",
        "Jane Austen",
        None,
    );
    fs::write(folder.join("notes.txt"), "not a book").unwrap();
    Library::create(folder, LibraryMode::Referenced).unwrap()
}

#[test]
fn test_sync_imports_the_books_of_the_folder_once() {
    let dir = TempDir::new();
    let folder = dir.join("Lecture");
    let mut library = folder_library(&folder);

    let events = Mutex::new(Vec::<ImportProgress>::new());
    let report = library
        .sync_folder(&ImportOptions::default(), &|event| {
            events.lock().unwrap().push(event);
        })
        .unwrap();
    assert_eq!(report.import.added.len(), 2, "{report:?}");
    assert!(report.import.failures.is_empty(), "notes.txt is not a book");
    assert!(!report.is_empty());
    assert_eq!(titles(&library), ["Dune", "Emma"]);
    let events = events.into_inner().unwrap();
    assert_eq!(events.first().unwrap().stage, ImportStage::Scanning);
    assert_eq!(events.last().unwrap().stage, ImportStage::Saving);

    // Known files are not read again: a corrupted one goes unnoticed.
    fs::write(folder.join("dune.epub"), b"PK\x03\x04 garbage").unwrap();
    let again = sync(&mut library);
    assert!(again.is_empty(), "{again:?}");
    assert_eq!(library.count().unwrap(), 2);
}

#[test]
fn test_sync_adds_new_flags_removed_and_relinks_moved_files() {
    let dir = TempDir::new();
    let folder = dir.join("Lecture");
    let mut library = folder_library(&folder);
    sync(&mut library);

    write_simple_epub(&folder.join("new.epub"), "Persuasion", "Jane Austen", None);
    fs::rename(folder.join("series/emma.epub"), folder.join("emma.epub")).unwrap();
    fs::remove_file(folder.join("dune.epub")).unwrap();

    let report = sync(&mut library);
    assert_eq!(report.import.added.len(), 1, "{report:?}");
    assert!(
        report.import.duplicates.is_empty(),
        "the moved file is no new book"
    );
    assert_eq!(report.relinked.len(), 1);
    assert_eq!(
        report.relinked[0].1,
        fs::canonicalize(folder.join("emma.epub")).unwrap()
    );
    assert_eq!(report.files.missing.len(), 1, "only Dune is still missing");
    assert!(report.files.missing[0].1.ends_with("dune.epub"));
    assert_eq!(titles(&library), ["Dune", "Emma", "Persuasion"]);

    write_simple_epub(&folder.join("dune.epub"), "Dune", "Frank Herbert", None);
    let report = sync(&mut library);
    assert_eq!(report.files.restored.len(), 1);
    assert!(report.files.missing.is_empty() && report.import.added.is_empty());
}

#[test]
fn test_sync_of_a_managed_library_only_checks_files() {
    let dir = TempDir::new();
    let root = dir.join("library");
    let mut library = Library::create(&root, LibraryMode::Managed).unwrap();
    write_simple_epub(&root.join("dropped.epub"), "Dropped", "Someone", None);

    let report = sync(&mut library);
    assert!(report.is_empty(), "{report:?}");
    assert_eq!(library.count().unwrap(), 0);
}
