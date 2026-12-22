//! Tests of marks and the actions on marked books: bulk edit, rename
//! preview, metadata written into many files.

use std::path::PathBuf;

use exlibrust_core::{BookFormat, FileRename, library::Edit};

use super::{
    update_tests::{book, loaded, press, screen, summary, type_text},
    *,
};
use crate::worker::RenamePlan;

fn status(app: &App) -> &str {
    &app.status.as_ref().unwrap().text
}

fn control(app: &mut App, character: char) {
    app.on_key_event(KeyEvent::new(
        KeyCode::Char(character),
        KeyModifiers::CONTROL,
    ));
}

/// `loaded` with books 1 and 3 marked (cursor ends on book 3's row).
fn marked() -> App {
    let mut app = loaded();
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char(' '));
    app.take_requests();
    app
}

pub(super) fn plan(
    ids: &[i64],
    renames: usize,
    referenced: usize,
    folder: Option<&str>,
) -> Response {
    let root = folder.unwrap_or("/library");
    Response::RenamePlan(Box::new(RenamePlan {
        ids: ids.iter().map(|id| BookId(*id)).collect(),
        folder: folder.map(PathBuf::from),
        pattern: "<author>/<title>".to_owned(),
        renames: (0..renames)
            .map(|index| FileRename {
                book: BookId(ids[index % ids.len()]),
                from: PathBuf::from(format!("/library/old/{index}.epub")),
                to: PathBuf::from(format!("{root}/Author/Title {index}.epub")),
            })
            .collect(),
        referenced,
    }))
}

#[test]
fn test_space_marks_and_moves_down_star_marks_every_book_shown() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char(' '));
    assert_eq!(app.selected, Some(1), "moved down");
    assert_eq!(app.marked_ids(), [BookId(1)]);
    press(&mut app, KeyCode::Char('k'));
    press(&mut app, KeyCode::Char(' '));
    assert!(app.marked.is_empty(), "unmarked");

    press(&mut app, KeyCode::Char('*'));
    assert_eq!(app.marked_ids(), [BookId(1), BookId(2), BookId(3)]);
    let rendered = screen(&app, 100, 10);
    assert!(rendered.contains("3 marked"), "{rendered}");
    assert!(rendered.contains("● Alpha") && rendered.contains("● ! Gamma"));
    press(&mut app, KeyCode::Char('*'));
    assert!(app.marked.is_empty(), "all marked: unmarked");
    assert!(!screen(&app, 100, 10).contains("marked"));
}

#[test]
fn test_marks_survive_the_search_and_esc_clears_them_before_quitting() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('/'));
    type_text(&mut app, "be");
    press(&mut app, KeyCode::Enter);
    app.on_response(Response::Books {
        generation: app.generation,
        books: vec![summary(2, "Beta")],
    });
    press(&mut app, KeyCode::Char('*'));
    assert_eq!(app.marked_ids(), [BookId(2)], "only the books shown");

    press(&mut app, KeyCode::Esc);
    assert!(app.query.search.is_none(), "the search goes first");
    app.on_response(Response::Books {
        generation: app.generation,
        books: vec![summary(1, "Alpha"), summary(2, "Beta")],
    });
    assert_eq!(app.marked_ids(), [BookId(2)]);
    press(&mut app, KeyCode::Esc);
    assert!(app.marked.is_empty() && !app.should_quit());
    assert_eq!(status(&app), "Marks cleared");
    press(&mut app, KeyCode::Esc);
    assert!(app.should_quit());
}

#[test]
fn test_marks_of_vanished_books_are_dropped() {
    let mut app = marked();
    // A hidden marked book comes after the shown ones.
    app.marked.insert(BookId(9));
    assert_eq!(app.marked_ids(), [BookId(1), BookId(3), BookId(9)]);
    app.on_response(Response::Removed(BookId(3)));
    assert_eq!(app.marked_ids(), [BookId(1), BookId(9)]);
    app.on_response(Response::Books {
        generation: app.generation,
        books: vec![summary(1, "Alpha"), summary(2, "Beta")],
    });
    assert_eq!(app.marked_ids(), [BookId(1)], "not in the library any more");
}

#[test]
fn test_edit_with_marks_opens_the_bulk_form_and_saves_the_edit() {
    let mut app = marked();
    press(&mut app, KeyCode::Char('e'));
    assert_eq!(
        app.take_requests(),
        [Request::MarkedBooks(vec![BookId(1), BookId(3)])]
    );
    assert_eq!(status(&app), "Loading 2 books…");
    app.on_response(Response::MarkedBooks(vec![book(1), book(3)]));
    assert!(matches!(app.mode, Mode::BulkEdit(_)));
    let rendered = screen(&app, 100, 24);
    assert!(rendered.contains("Edit 2 books"), "{rendered}");
    assert!(rendered.contains("^d clear on every book"), "key hints");

    // Nothing typed: nothing sent.
    press(&mut app, KeyCode::Enter);
    assert!(app.take_requests().is_empty());
    assert_eq!(status(&app), "Nothing to change");

    app.on_response(Response::MarkedBooks(vec![book(1), book(3)]));
    press(&mut app, KeyCode::Down);
    control(&mut app, 'u');
    type_text(&mut app, "Dune Saga");
    press(&mut app, KeyCode::Enter);
    let [Request::BulkEdit { ids, edit }]: [Request; 1] = app.take_requests().try_into().unwrap()
    else {
        panic!("expected a bulk edit");
    };
    assert_eq!(ids, [BookId(1), BookId(3)]);
    assert_eq!(edit.series, Edit::Set("Dune Saga".into()));
    assert_eq!(status(&app), "Saving 2 books…");

    app.on_response(Response::BulkEdited {
        ids: vec![BookId(1), BookId(3)],
        changed: vec![BookId(1)],
        renamed: 1,
    });
    assert_eq!(status(&app), "Saved 1 book (1 unchanged), 1 file renamed");
    let requests = app.take_requests();
    assert!(matches!(requests[0], Request::Books { .. }));
    assert_eq!(
        requests[1..],
        [Request::Book(BookId(3))],
        "selected, edited"
    );
}

#[test]
fn test_bulk_form_is_cancelled_and_late_books_are_ignored() {
    let mut app = marked();
    press(&mut app, KeyCode::Char('e'));
    press(&mut app, KeyCode::Char('/'));
    app.on_response(Response::MarkedBooks(vec![book(1)]));
    assert!(matches!(app.mode, Mode::Search(_)), "not while searching");
    press(&mut app, KeyCode::Esc);
    app.on_response(Response::MarkedBooks(vec![book(1)]));
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Browse));
    app.take_requests();
    assert!(app.take_requests().is_empty());
}

#[test]
fn test_bulk_save_offers_to_write_the_changed_epubs() {
    let mut app = marked();
    app.books[2].format = Some(BookFormat::Cbz);
    app.on_response(Response::BulkEdited {
        ids: vec![BookId(1), BookId(3)],
        changed: vec![BookId(1), BookId(3)],
        renamed: 0,
    });
    let Mode::ConfirmWriteMany { ids } = &app.mode else {
        panic!("expected the write confirmation");
    };
    assert_eq!(ids, &[BookId(1)], "the comic cannot hold the metadata");
    let rendered = screen(&app, 100, 24);
    assert!(
        rendered.contains("into the EPUB files of 1 book?"),
        "{rendered}"
    );
    app.take_requests();
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(
        app.take_requests(),
        [Request::WriteMetadataMany(vec![BookId(1)])]
    );
}

#[test]
fn test_bulk_save_asks_nothing_without_changed_epub() {
    let mut app = marked();
    app.on_response(Response::BulkEdited {
        ids: vec![BookId(1), BookId(3)],
        changed: Vec::new(),
        renamed: 0,
    });
    assert!(matches!(app.mode, Mode::Browse), "only locks changed");

    app.books[2].format = Some(BookFormat::Cbz);
    app.on_response(Response::BulkEdited {
        ids: vec![BookId(3)],
        changed: vec![BookId(3)],
        renamed: 0,
    });
    assert!(matches!(app.mode, Mode::Browse), "comics only");
    assert_eq!(status(&app), "Saved 1 book");

    // A book not listed (filtered out) is offered: the writer decides.
    app.on_response(Response::BulkEdited {
        ids: vec![BookId(9)],
        changed: vec![BookId(9)],
        renamed: 0,
    });
    assert!(matches!(app.mode, Mode::ConfirmWriteMany { .. }));
}

#[test]
fn test_w_with_marks_writes_many_files_with_progress() {
    let mut app = marked();
    press(&mut app, KeyCode::Char('w'));
    let rendered = screen(&app, 100, 24);
    assert!(
        rendered.contains("into the EPUB files of 2 books?"),
        "{rendered}"
    );
    press(&mut app, KeyCode::Char('x'));
    assert!(matches!(app.mode, Mode::ConfirmWriteMany { .. }));
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(
        app.take_requests(),
        [Request::WriteMetadataMany(vec![BookId(1), BookId(3)])]
    );
    press(&mut app, KeyCode::Char('w'));
    assert_eq!(status(&app), "Metadata is already being written");

    app.on_response(Response::WriteProgress { done: 1, total: 2 });
    assert!(screen(&app, 100, 10).contains("Writing metadata 1/2"));
    app.on_response(Response::MetadataWrittenMany {
        ids: vec![BookId(1), BookId(3)],
        written: 1,
        skipped: 1,
        failed: 1,
    });
    assert_eq!(
        status(&app),
        "Metadata written into 1 file, 1 book without an EPUB file skipped, 1 failed (see the log)"
    );
    assert!(app.status.as_ref().unwrap().error);
    assert!(app.writing.is_none());
    app.on_response(Response::WriteProgress { done: 2, total: 2 });
    assert!(app.writing.is_none(), "late progress ignored");

    press(&mut app, KeyCode::Char('w'));
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Browse));
}

#[test]
fn test_rename_previews_then_renames_the_selected_book() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('R'));
    assert_eq!(
        app.take_requests(),
        [Request::PlanRenames {
            ids: vec![BookId(1)],
            folder: None
        }]
    );
    app.on_response(plan(&[1], 0, 0, None));
    assert!(matches!(app.mode, Mode::Browse));
    assert_eq!(status(&app), "Every file already follows the pattern");

    press(&mut app, KeyCode::Char('R'));
    app.on_response(plan(&[1], 1, 0, None));
    let rendered = screen(&app, 100, 24);
    assert!(rendered.contains("Rename files"), "{rendered}");
    assert!(rendered.contains("<author>/<title>"));
    assert!(rendered.contains("old/0.epub"), "relative to the library");
    assert!(rendered.contains("→ Author/Title 0.epub"));
    assert!(rendered.contains("1 file to rename"));
    assert!(!rendered.contains("outside the library"));
    assert!(rendered.contains("Enter rename"));
    app.take_requests();
    press(&mut app, KeyCode::Char('x'));
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.take_requests(),
        [Request::Rename {
            ids: vec![BookId(1)],
            folder: None
        }]
    );
    assert_eq!(status(&app), "Renaming 1 file…");
    app.on_response(Response::Renamed(vec![FileRename {
        book: BookId(1),
        from: PathBuf::from("/a"),
        to: PathBuf::from("/b"),
    }]));
    assert_eq!(status(&app), "Renamed 1 file");
    assert_eq!(app.take_requests().len(), 2, "listing and detail");
}

#[test]
fn test_rename_of_referenced_files_asks_for_a_folder() {
    let mut app = marked();
    press(&mut app, KeyCode::Char('R'));
    app.take_requests();
    app.on_response(plan(&[1, 3], 0, 2, None));
    let rendered = screen(&app, 110, 24);
    assert!(
        rendered.contains("2 files outside the library"),
        "{rendered}"
    );
    assert!(rendered.contains("Every file already follows the pattern."));
    press(&mut app, KeyCode::Enter);
    assert_eq!(status(&app), "Every file already follows the pattern");

    type_text(&mut app, "/nonexistent-exlibrust");
    assert!(screen(&app, 110, 24).contains("Enter preview"));
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.take_requests(),
        [Request::PlanRenames {
            ids: vec![BookId(1), BookId(3)],
            folder: Some(PathBuf::from("/nonexistent-exlibrust"))
        }]
    );
    assert!(screen(&app, 110, 24).contains("Preparing the preview"));
    press(&mut app, KeyCode::Enter);
    assert!(app.take_requests().is_empty(), "waiting for the plan");

    // A failed plan lets the user try again.
    app.on_response(Response::Failed("no such folder".into()));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.take_requests().len(), 1);

    app.on_response(plan(&[1, 3], 30, 2, Some("/nonexistent-exlibrust")));
    let rendered = screen(&app, 110, 24);
    assert!(
        rendered.contains("/nonexistent-exlibrust/Author/Title 0.epub"),
        "{rendered}"
    );
    assert!(rendered.contains("30 files to rename (1–"));
    for _ in 0..40 {
        press(&mut app, KeyCode::Down);
    }
    press(&mut app, KeyCode::PageUp);
    press(&mut app, KeyCode::PageDown);
    assert!(
        screen(&app, 110, 24).contains("Title 29.epub"),
        "scrolled to the end"
    );
    press(&mut app, KeyCode::Up);
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Enter);
    let [Request::Rename { folder, .. }]: [Request; 1] = app.take_requests().try_into().unwrap()
    else {
        panic!("expected a rename");
    };
    assert_eq!(folder, Some(PathBuf::from("/nonexistent-exlibrust")));
}

#[test]
fn test_rename_plans_for_other_books_or_modes_are_ignored() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('R'));
    app.on_response(plan(&[1], 1, 1, None));
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Browse));
    press(&mut app, KeyCode::Char('?'));
    app.on_response(plan(&[1], 1, 0, None));
    assert!(matches!(app.mode, Mode::Help), "not over another popup");
    press(&mut app, KeyCode::Esc);
    app.on_response(plan(&[1], 1, 1, None));
    app.on_response(plan(&[2], 5, 0, None));
    let Mode::Rename(dialog) = &app.mode else {
        panic!("expected the rename dialog");
    };
    assert_eq!(dialog.plan.ids, [BookId(1)], "another selection's plan");

    let mut empty = App::default();
    press(&mut empty, KeyCode::Char('R'));
    assert_eq!(status(&empty), "No book selected");
}
