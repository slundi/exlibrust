//! Bulk edits through the public API: one transaction, locks, renames,
//! series numbering, tags.

mod common;

use std::{fs, path::PathBuf};

use common::{TempDir, image, write_zip};
use exlibrust_core::{
    BookId, BookMetadata, BookQuery, BulkEdit, Error, FieldSet, ImportOptions, Library,
    LibraryMode, library::Edit,
};

/// Three untitled-series comics, imported in name order: "Black Swordsman",
/// "Golden Age", "Lost Children", tagged `old` and `shared`.
fn library(dir: &TempDir, mode: LibraryMode) -> (Library, Vec<BookId>) {
    let sources = dir.join("sources");
    fs::create_dir_all(&sources).unwrap();
    for (file, title) in [
        ("a.cbz", "Black Swordsman"),
        ("b.cbz", "Golden Age"),
        ("c.cbz", "Lost Children"),
    ] {
        let info = format!(
            "<ComicInfo><Title>{title}</Title><Writer>Kentaro Miura</Writer>\
             <Genre>old, shared</Genre></ComicInfo>"
        );
        write_zip(
            &sources.join(file),
            &[
                ("01.png", &image(title)),
                ("ComicInfo.xml", info.as_bytes()),
            ],
        );
    }
    let mut library = Library::create(&dir.join("library"), mode).unwrap();
    let added = library
        .import(&[sources], &ImportOptions::default(), &|_| {})
        .unwrap()
        .added;
    assert_eq!(added.len(), 3);
    (library, added)
}

fn metadata(library: &Library, id: BookId) -> BookMetadata {
    library.book(id).unwrap().metadata
}

fn path_of(library: &Library, id: BookId) -> PathBuf {
    library.book(id).unwrap().files[0].path.clone()
}

fn search(library: &Library, text: &str) -> usize {
    library
        .books(&BookQuery {
            search: Some(text.into()),
            ..Default::default()
        })
        .unwrap()
        .len()
}

#[test]
fn test_series_renumbering_follows_the_given_order_and_renames() {
    let dir = TempDir::new();
    let (mut library, ids) = library(&dir, LibraryMode::Managed);
    let order = [ids[2], ids[0], ids[1]];
    let edit = BulkEdit {
        series: Edit::Set("Berserk".into()),
        renumber_from: Some(1.0),
        ..Default::default()
    };
    let report = library.bulk_edit(&order, &edit).unwrap();
    assert_eq!(report.changed, order);
    assert_eq!(report.renamed.len(), 3);

    let numbers: Vec<Option<f32>> = order
        .iter()
        .map(|id| metadata(&library, *id).series_index)
        .collect();
    assert_eq!(numbers, [Some(1.0), Some(2.0), Some(3.0)]);
    assert_eq!(
        path_of(&library, ids[2]),
        library
            .root()
            .join("Kentaro Miura/Berserk/1 - Lost Children.cbz")
    );
    for rename in &report.renamed {
        assert!(rename.to.is_file() && !rename.from.exists());
    }
    for id in ids {
        let book = library.book(id).unwrap();
        assert_eq!(book.locked, FieldSet::SERIES);
        assert_eq!(book.metadata.series.as_deref(), Some("Berserk"));
    }
    assert_eq!(search(&library, "berserk"), 3, "full-text index updated");
}

#[test]
fn test_tags_and_fields_are_edited_and_locked() {
    let dir = TempDir::new();
    let (mut library, ids) = library(&dir, LibraryMode::Referenced);
    let edit = BulkEdit {
        language: Edit::Set("ja".into()),
        publisher: Edit::Set("Hakusensha".into()),
        year: Edit::Set(1989),
        authors: Edit::Set(vec!["Kentaro Miura".into(), "Studio Gaga".into()]),
        remove_tags: vec!["OLD".into()],
        add_tags: vec!["seinen".into()],
        ..Default::default()
    };
    let report = library.bulk_edit(&ids, &edit).unwrap();
    assert_eq!(report.changed, ids);
    assert!(report.renamed.is_empty(), "referenced files never move");

    let edited = metadata(&library, ids[1]);
    assert_eq!(edited.language.as_deref(), Some("ja"));
    assert_eq!(edited.publisher.as_deref(), Some("Hakusensha"));
    assert_eq!(edited.year, Some(1989));
    assert_eq!(edited.authors, ["Kentaro Miura", "Studio Gaga"]);
    assert_eq!(edited.tags, ["shared", "seinen"]);
    assert_eq!(edited.title.as_deref(), Some("Golden Age"), "untouched");
    assert_eq!(search(&library, "gaga"), 3);

    // Locked fields resist automatic merges.
    let incoming = BookMetadata {
        language: Some("en".into()),
        synopsis: Some("Guts.".into()),
        ..Default::default()
    };
    assert_eq!(
        library.merge_metadata(ids[1], &incoming).unwrap(),
        FieldSet::SYNOPSIS
    );
    assert_eq!(metadata(&library, ids[1]).language.as_deref(), Some("ja"));
}

#[test]
fn test_books_already_matching_are_only_locked() {
    let dir = TempDir::new();
    let (mut library, ids) = library(&dir, LibraryMode::Managed);
    let edit = BulkEdit {
        authors: Edit::Set(vec!["Kentaro Miura".into()]),
        ..Default::default()
    };
    let before: Vec<PathBuf> = ids.iter().map(|id| path_of(&library, *id)).collect();
    let report = library.bulk_edit(&[ids[0], ids[0]], &edit).unwrap();
    assert!(report.changed.is_empty() && report.renamed.is_empty());
    assert_eq!(library.book(ids[0]).unwrap().locked, FieldSet::AUTHORS);
    assert_eq!(library.book(ids[1]).unwrap().locked, FieldSet::EMPTY);
    assert_eq!(path_of(&library, ids[0]), before[0]);
}

#[test]
fn test_empty_edit_and_empty_selection_do_nothing() {
    let dir = TempDir::new();
    let (mut library, ids) = library(&dir, LibraryMode::Managed);
    let report = library.bulk_edit(&ids, &BulkEdit::default()).unwrap();
    assert_eq!(report, Default::default());
    assert_eq!(library.book(ids[0]).unwrap().locked, FieldSet::EMPTY);
    let edit = BulkEdit {
        year: Edit::Set(2000),
        ..Default::default()
    };
    assert!(library.bulk_edit(&[], &edit).unwrap().changed.is_empty());
}

#[test]
fn test_unknown_book_cancels_the_whole_edit() {
    let dir = TempDir::new();
    let (mut library, ids) = library(&dir, LibraryMode::Managed);
    let before = path_of(&library, ids[0]);
    let edit = BulkEdit {
        series: Edit::Set("Berserk".into()),
        tags: Edit::Clear,
        ..Default::default()
    };
    assert!(matches!(
        library.bulk_edit(&[ids[0], BookId(404)], &edit),
        Err(Error::BookNotFound(404))
    ));
    let book = library.book(ids[0]).unwrap();
    assert_eq!(book.metadata.series, None);
    assert_eq!(book.metadata.tags, ["old", "shared"]);
    assert_eq!(book.locked, FieldSet::EMPTY);
    assert_eq!(path_of(&library, ids[0]), before);
    assert!(before.is_file());
}

#[test]
fn test_cleared_tags_leave_no_orphans_in_search() {
    let dir = TempDir::new();
    let (mut library, ids) = library(&dir, LibraryMode::Referenced);
    let edit = BulkEdit {
        tags: Edit::Clear,
        ..Default::default()
    };
    library.bulk_edit(&ids, &edit).unwrap();
    assert_eq!(search(&library, "shared"), 0);
    for id in &ids {
        assert!(metadata(&library, *id).tags.is_empty());
    }
}
