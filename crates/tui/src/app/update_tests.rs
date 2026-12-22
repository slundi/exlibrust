//! Tests of the application updates: keys, worker answers, requests.

use std::path::PathBuf;

use exlibrust_core::{
    BookFile, BookFormat, BookMetadata, FieldSet, ImportStage, Isbn, MediaKind, RemoveFiles,
};
use ratatui::{Terminal, backend::TestBackend, crossterm::event::KeyEvent};

use super::*;

pub(super) fn summary(id: i64, title: &str) -> BookSummary {
    BookSummary {
        id: BookId(id),
        title: Some(title.to_owned()),
        authors: vec![format!("Author {id}")],
        series: (id == 2).then(|| "Saga".to_owned()),
        series_index: (id == 2).then_some(10.0),
        language: Some("en".to_owned()),
        media_kind: MediaKind::Book,
        format: Some(BookFormat::Epub),
        missing: id == 3,
    }
}

pub(super) fn book(id: i64) -> Book {
    Book {
        id: BookId(id),
        metadata: BookMetadata {
            title: Some(format!("Book {id}")),
            authors: vec!["Frank Herbert".into()],
            synopsis: Some("Spice.\nMore spice.".into()),
            isbn: Some(Isbn::parse("9780441013593").unwrap()),
            language: Some("en".into()),
            publisher: Some("Ace".into()),
            series: Some("Dune".into()),
            series_index: Some(1.0),
            tags: vec!["sf".into()],
            year: None,
        },
        media_kind: MediaKind::Manga,
        files: vec![BookFile {
            path: PathBuf::from("/books/dune.epub"),
            format: BookFormat::Epub,
            size: 2048,
            hash: String::new(),
            missing: true,
            managed: true,
        }],
        locked: FieldSet::TITLE | FieldSet::TAGS,
        has_cover: false,
        added_at: 0,
        updated_at: 0,
    }
}

/// App showing three books, the first selected, requests drained.
pub(super) fn loaded() -> App {
    let mut app = App::new("/library".to_owned());
    app.take_requests();
    app.on_response(Response::Books {
        generation: app.generation,
        books: vec![summary(1, "Alpha"), summary(2, "Beta"), summary(3, "Gamma")],
    });
    assert_eq!(app.take_requests(), [Request::Book(BookId(1))]);
    app
}

pub(super) fn press(app: &mut App, code: KeyCode) {
    app.on_key(code);
}

pub(super) fn type_text(app: &mut App, text: &str) {
    for character in text.chars() {
        app.on_key(KeyCode::Char(character));
    }
}

pub(super) fn screen(app: &App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| app.view(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    buffer
        .content()
        .chunks(usize::from(buffer.area.width))
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>() + "\n")
        .collect()
}

fn latest_books_request(app: &mut App) -> BookQuery {
    match app.take_requests().pop() {
        Some(Request::Books { query, .. }) => query,
        other => panic!("expected a book listing request, got {other:?}"),
    }
}

#[test]
fn test_new_app_requests_the_listing() {
    let mut app = App::new("/library".to_owned());
    assert_eq!(
        app.take_requests(),
        [Request::Books {
            generation: 1,
            query: BookQuery::default()
        }]
    );
    assert!(app.take_requests().is_empty());
}

#[test]
fn test_stale_listings_are_ignored() {
    let mut app = loaded();
    app.on_response(Response::Books {
        generation: app.generation - 1,
        books: Vec::new(),
    });
    assert_eq!(app.books.len(), 3);
}

#[test]
fn test_navigation_moves_and_loads_the_selection() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('j'));
    assert_eq!(app.take_requests(), [Request::Book(BookId(2))]);
    press(&mut app, KeyCode::Char('G'));
    assert_eq!(app.selected, Some(2));
    press(&mut app, KeyCode::Down);
    assert!(
        app.take_requests()
            .iter()
            .all(|request| *request == Request::Book(BookId(3)))
    );
    assert_eq!(app.selected, Some(2), "bounded at the end");
    press(&mut app, KeyCode::Char('g'));
    assert_eq!(app.selected, Some(0));
    press(&mut app, KeyCode::Up);
    assert_eq!(app.selected, Some(0), "bounded at the start");
    press(&mut app, KeyCode::PageDown);
    assert_eq!(app.selected, Some(2));
    app.on_key_event(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    assert_eq!(app.selected, Some(0));
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Home);
    assert_eq!(app.selected, Some(0));
}

#[test]
fn test_listing_update_keeps_or_clamps_the_selection() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('G'));
    app.take_requests();
    app.on_response(Response::Books {
        generation: app.generation,
        books: vec![summary(3, "Gamma"), summary(1, "Alpha")],
    });
    assert_eq!(app.selected, Some(0), "same book, new position");
    assert!(
        app.take_requests().is_empty(),
        "no reload for the same book"
    );
    app.on_response(Response::Books {
        generation: app.generation,
        books: vec![summary(1, "Alpha")],
    });
    assert_eq!(app.selected, Some(0));
    assert_eq!(app.take_requests(), [Request::Book(BookId(1))]);
    app.on_response(Response::Books {
        generation: app.generation,
        books: Vec::new(),
    });
    assert_eq!(app.selected, None);
    assert!(app.take_requests().is_empty());
}

#[test]
fn test_search_filters_as_you_type() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('/'));
    type_text(&mut app, "du");
    assert_eq!(latest_books_request(&mut app).search.as_deref(), Some("du"));
    press(&mut app, KeyCode::Down);
    assert_eq!(app.selected, Some(1), "arrows move while searching");
    assert!(screen(&app, 60, 10).contains("/du"));
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.mode, Mode::Browse));
    assert_eq!(
        app.query.search.as_deref(),
        Some("du"),
        "Enter keeps the filter"
    );
    assert!(!app.should_quit());
    app.take_requests();

    press(&mut app, KeyCode::Esc);
    assert!(!app.should_quit(), "first Esc clears the filter");
    assert_eq!(latest_books_request(&mut app).search, None);

    press(&mut app, KeyCode::Char('/'));
    type_text(&mut app, "x");
    press(&mut app, KeyCode::Backspace);
    assert_eq!(
        latest_books_request(&mut app).search,
        None,
        "blank search lists everything"
    );
    press(&mut app, KeyCode::Up);
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Browse));
}

#[test]
fn test_sort_keys_cycle_and_reverse() {
    let mut app = loaded();
    for expected in [
        SortKey::Author,
        SortKey::Series,
        SortKey::Added,
        SortKey::Title,
    ] {
        press(&mut app, KeyCode::Char('s'));
        assert_eq!(latest_books_request(&mut app).sort, expected);
    }
    press(&mut app, KeyCode::Char('S'));
    assert!(latest_books_request(&mut app).descending);
    press(&mut app, KeyCode::Char('r'));
    assert!(
        latest_books_request(&mut app).descending,
        "reload keeps the query"
    );
}

#[test]
fn test_import_dialog_completes_and_starts_an_import() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('i'));
    press(&mut app, KeyCode::Enter);
    assert!(app.status.as_ref().unwrap().error, "empty path refused");
    type_text(&mut app, "Cargo.to");
    press(&mut app, KeyCode::Tab);
    let Mode::Import { input, .. } = &app.mode else {
        panic!("import dialog closed");
    };
    assert_eq!(input.value(), "Cargo.toml");
    press(&mut app, KeyCode::Backspace);
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.take_requests(),
        [Request::Import {
            paths: vec![PathBuf::from("Cargo.tom")],
            in_place: false,
        }]
    );
    assert_eq!(
        app.progress.map(|progress| progress.stage),
        Some(ImportStage::Scanning)
    );

    press(&mut app, KeyCode::Char('i'));
    assert!(matches!(app.mode, Mode::Browse), "one import at a time");
    assert!(
        app.status
            .as_ref()
            .unwrap()
            .text
            .contains("already running")
    );

    app.on_response(Response::Progress(ImportProgress {
        stage: ImportStage::Reading,
        done: 2,
        total: 5,
    }));
    assert!(screen(&app, 100, 12).contains("Importing: reading 2/5"));
    app.on_response(Response::Imported {
        added: 1,
        duplicates: 2,
        failures: 1,
    });
    assert!(app.progress.is_none());
    let status = app.status.clone().unwrap();
    assert_eq!(
        status.text,
        "Imported 1 book, skipped 2 duplicates, 1 failure (see the log)"
    );
    assert!(status.error);
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Books { .. }]
    ));

    press(&mut app, KeyCode::Char('i'));
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Browse) && !app.should_quit());
    app.on_response(Response::ImportFailed("boom".into()));
    assert_eq!(app.status.unwrap().text, "Import failed: boom");
}

#[test]
fn test_import_dialog_ctrl_r_imports_in_place_in_managed_library() {
    let mut app = loaded();
    let ctrl_r = KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL);
    press(&mut app, KeyCode::Char('i'));
    assert!(screen(&app, 100, 24).contains("Files: copied into the library"));
    app.on_key_event(ctrl_r);
    let rendered = screen(&app, 100, 24);
    assert!(
        rendered.contains("Files: left where they are"),
        "{rendered}"
    );
    assert!(rendered.contains("^r copy / leave in place"), "{rendered}");
    type_text(&mut app, "~/Lecture");
    let Mode::Import { input, .. } = &app.mode else {
        panic!("import dialog closed");
    };
    assert_eq!(input.value(), "~/Lecture", "Ctrl-r is not typed");
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.take_requests(),
        [Request::Import {
            paths: vec![exlibrust_core::config::expand_home("~/Lecture")],
            in_place: true,
        }]
    );
    app.on_response(Response::Imported {
        added: 1,
        duplicates: 0,
        failures: 0,
    });
    app.take_requests();

    press(&mut app, KeyCode::Char('i'));
    assert!(
        screen(&app, 100, 24).contains("Files: left where they are"),
        "the choice is kept for the next import"
    );
}

#[test]
fn test_import_dialog_has_no_in_place_choice_in_referenced_library() {
    let mut app = loaded();
    app.set_library_mode(LibraryMode::Referenced);
    press(&mut app, KeyCode::Char('i'));
    app.on_key_event(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    let rendered = screen(&app, 100, 24);
    assert!(!rendered.contains("Files:"), "{rendered}");
    assert!(!rendered.contains("^r"), "{rendered}");
    type_text(&mut app, "book.epub");
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.take_requests(),
        [Request::Import {
            paths: vec![PathBuf::from("book.epub")],
            in_place: false,
        }]
    );
}

#[test]
fn test_start_sync_only_in_referenced_library_and_shows_result() {
    let mut app = loaded();
    app.start_sync();
    assert!(app.take_requests().is_empty(), "managed: nothing to sync");
    assert!(app.progress.is_none());

    app.set_library_mode(LibraryMode::Referenced);
    app.start_sync();
    assert_eq!(app.take_requests(), [Request::SyncFolder]);
    assert!(screen(&app, 100, 12).contains("Importing"));
    press(&mut app, KeyCode::Char('i'));
    assert!(
        matches!(app.mode, Mode::Browse),
        "no import during the sync"
    );

    app.on_response(Response::Synced(crate::worker::SyncCounts {
        added: 2,
        ..Default::default()
    }));
    assert!(app.progress.is_none());
    let status = app.status.clone().unwrap();
    assert_eq!(status.text, "Library folder: 2 new books");
    assert!(!status.error);
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Books { .. }]
    ));

    app.on_response(Response::Synced(crate::worker::SyncCounts {
        missing: 1,
        ..Default::default()
    }));
    assert!(app.status.unwrap().error, "missing files are a warning");
}

#[test]
fn test_edit_form_saves_and_reloads() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('e'));
    assert!(app.status.as_ref().unwrap().error, "detail not loaded yet");
    app.on_response(Response::Book {
        book: Box::new(book(2)),
        cover: None,
    });
    assert!(app.detail.is_none(), "answer for another book is ignored");
    app.on_response(Response::Book {
        book: Box::new(book(1)),
        cover: None,
    });
    press(&mut app, KeyCode::Char('e'));
    assert!(screen(&app, 100, 24).contains("Edit metadata"));
    type_text(&mut app, " II");
    press(&mut app, KeyCode::Enter);
    let requests = app.take_requests();
    let [Request::Save { id, metadata, lock }] = requests.as_slice() else {
        panic!("expected a save, got {requests:?}");
    };
    assert_eq!(
        (*id, metadata.title.as_deref(), *lock),
        (BookId(1), Some("Book 1 II"), FieldSet::TITLE)
    );
    assert!(matches!(app.mode, Mode::Browse));

    app.on_response(Response::Saved(BookId(1)));
    assert_eq!(app.status.as_ref().unwrap().text, "Saved");
    let requests = app.take_requests();
    assert!(matches!(
        requests.as_slice(),
        [Request::Books { .. }, Request::Book(BookId(1))]
    ));

    press(&mut app, KeyCode::Char('e'));
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Browse));
    assert!(app.take_requests().is_empty());
}

#[test]
fn test_remove_needs_confirmation() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('d'));
    assert!(screen(&app, 100, 20).contains("Remove “Alpha” from the library?"));
    press(&mut app, KeyCode::Char('x'));
    assert!(
        matches!(app.mode, Mode::ConfirmRemove { .. }),
        "other keys keep asking"
    );
    press(&mut app, KeyCode::Char('n'));
    assert!(app.take_requests().is_empty());

    press(&mut app, KeyCode::Delete);
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(
        app.take_requests(),
        [Request::Remove {
            id: BookId(1),
            files: RemoveFiles::Keep
        }]
    );
    press(&mut app, KeyCode::Char('d'));
    press(&mut app, KeyCode::Char('D'));
    assert_eq!(
        app.take_requests(),
        [Request::Remove {
            id: BookId(1),
            files: RemoveFiles::Delete
        }]
    );
    app.on_response(Response::Removed(BookId(1)));
    assert_eq!(app.status.as_ref().unwrap().text, "Removed");
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Books { .. }]
    ));

    let mut empty = App::default();
    press(&mut empty, KeyCode::Char('d'));
    assert!(matches!(empty.mode, Mode::Browse), "nothing to remove");
}

#[test]
fn test_check_files_and_failures_update_the_status() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('c'));
    assert_eq!(app.take_requests(), [Request::CheckFiles]);
    app.on_response(Response::Checked {
        missing: 1,
        restored: 2,
    });
    let status = app.status.clone().unwrap();
    assert_eq!(status.text, "1 missing file, 2 found again");
    assert!(status.error);
    app.on_response(Response::Failed("database locked".into()));
    assert!(screen(&app, 100, 12).contains("database locked"));
}

#[test]
fn test_help_popup_closes_on_any_key() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('?'));
    let rendered = screen(&app, 100, 24);
    assert!(rendered.contains("Keys") && rendered.contains("check for missing files"));
    press(&mut app, KeyCode::Char('q'));
    assert!(matches!(app.mode, Mode::Browse));
    assert!(!app.should_quit(), "the key only closes the popup");
}

#[test]
fn test_control_c_and_closed_input_quit_from_any_mode() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('/'));
    app.on_message(Message::Terminal(Event::Key(KeyEvent::new(
        KeyCode::Char('c'),
        KeyModifiers::CONTROL,
    ))));
    assert!(app.should_quit());

    let mut app = loaded();
    let mut release = KeyEvent::from(KeyCode::Char('q'));
    release.kind = KeyEventKind::Release;
    app.on_message(Message::Terminal(Event::Key(release)));
    app.on_message(Message::Terminal(Event::FocusGained));
    assert!(!app.should_quit(), "releases and other events are ignored");
    app.on_message(Message::InputClosed);
    assert!(app.should_quit());
}

#[test]
fn test_removing_the_shown_book_clears_the_detail() {
    let mut app = loaded();
    app.on_response(Response::Book {
        book: Box::new(book(1)),
        cover: None,
    });
    app.on_response(Response::Removed(BookId(2)));
    assert!(app.detail.is_some(), "another book was removed");
    app.on_response(Response::Removed(BookId(1)));
    assert!(app.detail.is_none());
}
