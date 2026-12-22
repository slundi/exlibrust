//! Tests of the mouse on the library screen and its popups: clicks on what
//! the last render drew (books, headings, hints, inputs, form fields, list
//! rows), double clicks, the wheel.

use exlibrust_core::{ImageChoice, RemoveFiles, SendOptions, SortKey, library::Edit};
use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

use super::{
    devices_tests::{copy, device, estimate_request, plates, send_dialog, thumbnail_request},
    duplicates_tests,
    fetch_tests::picker,
    update_tests::{book, loaded, press, screen, type_text},
    *,
};
use crate::form::LABEL_WIDTH;

/// Screen size of the tests.
const SIZE: (u16, u16) = (100, 24);

fn mouse(app: &mut App, kind: MouseEventKind, (column, row): (u16, u16)) {
    app.on_message(Message::Terminal(Event::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    })));
}

fn click(app: &mut App, cell: (u16, u16)) {
    mouse(app, MouseEventKind::Down(MouseButton::Left), cell);
}

fn wheel(app: &mut App, down: bool) {
    let kind = if down {
        MouseEventKind::ScrollDown
    } else {
        MouseEventKind::ScrollUp
    };
    mouse(app, kind, (1, 1));
}

/// Renders the app (which records what a click lands on) and finds the
/// first cell, from the top, where `text` is drawn.
fn find(app: &App, text: &str) -> (u16, u16) {
    let shown = screen(app, SIZE.0, SIZE.1);
    for (row, line) in shown.lines().enumerate() {
        if let Some(byte) = line.find(text) {
            let column = line[..byte].chars().count();
            return (u16::try_from(column).unwrap(), u16::try_from(row).unwrap());
        }
    }
    panic!("{text:?} is not on screen:\n{shown}");
}

/// Clicks where `text` is drawn.
fn click_on(app: &mut App, text: &str) {
    let cell = find(app, text);
    click(app, cell);
}

/// The query of the last book listing asked for.
fn listing(app: &mut App) -> BookQuery {
    match app.take_requests().pop() {
        Some(Request::Books { query, .. }) => query,
        other => panic!("expected a book listing, got {other:?}"),
    }
}

fn status(app: &App) -> &str {
    &app.status.as_ref().unwrap().text
}

#[test]
fn test_the_library_asks_for_the_mouse_when_configured() {
    let mut app = loaded();
    assert!(!app.wants_mouse(), "off unless the configuration says so");
    app.set_mouse(true);
    assert!(app.wants_mouse());
    press(&mut app, KeyCode::Char('?'));
    assert!(app.wants_mouse(), "popups too");
}

#[test]
fn test_click_selects_a_book_and_a_double_click_opens_it() {
    let mut app = loaded();
    let beta = find(&app, "Beta");
    click(&mut app, beta);
    assert_eq!(app.selected, Some(1));
    assert_eq!(app.take_requests(), [Request::Book(BookId(2))]);

    click(&mut app, beta);
    assert_eq!(app.take_requests(), [Request::Open(BookId(2))]);
    assert_eq!(status(&app), "Opening Beta…");

    // Below the last book, and on the border: nothing.
    let (column, row) = find(&app, "Gamma");
    click(&mut app, (column, row + 2));
    click(&mut app, (0, row));
    assert!(app.take_requests().is_empty());
    assert_eq!(app.selected, Some(1));
}

#[test]
fn test_click_on_a_heading_sorts_by_it_then_reverses() {
    let mut app = loaded();
    click_on(&mut app, "Author");
    let query = listing(&mut app);
    assert_eq!((query.sort, query.descending), (SortKey::Author, false));

    click_on(&mut app, "Author ▲");
    let query = listing(&mut app);
    assert_eq!((query.sort, query.descending), (SortKey::Author, true));

    click_on(&mut app, "Series");
    let query = listing(&mut app);
    assert_eq!((query.sort, query.descending), (SortKey::Series, false));

    click_on(&mut app, "Fmt");
    assert!(app.take_requests().is_empty(), "the format does not sort");
}

#[test]
fn test_wheel_moves_through_the_books() {
    let mut app = loaded();
    wheel(&mut app, true);
    assert_eq!(app.selected, Some(2), "three books down, kept in the list");
    assert_eq!(app.take_requests(), [Request::Book(BookId(3))]);
    wheel(&mut app, false);
    assert_eq!(app.selected, Some(0));
    assert_eq!(app.take_requests(), [Request::Book(BookId(1))]);
}

#[test]
fn test_hints_press_their_keys_and_a_click_closes_the_help() {
    let mut app = loaded();
    click_on(&mut app, "? help");
    assert!(matches!(app.mode, Mode::Help));
    click(&mut app, (0, 0));
    assert!(matches!(app.mode, Mode::Browse), "any click closes it");

    click_on(&mut app, "d remove");
    assert!(matches!(app.mode, Mode::ConfirmRemove { .. }));
    // The popup's own hints are buttons too.
    click_on(&mut app, "n cancel");
    assert!(matches!(app.mode, Mode::Browse));
    assert!(app.take_requests().is_empty());
    press(&mut app, KeyCode::Char('d'));
    click_on(&mut app, "y remove");
    assert_eq!(
        app.take_requests(),
        [Request::Remove {
            id: BookId(1),
            files: RemoveFiles::Keep,
        }]
    );
}

#[test]
fn test_click_in_the_search_line_moves_the_cursor() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('/'));
    type_text(&mut app, "dune");
    app.take_requests();
    let (column, row) = find(&app, "/dune");
    // The prompt, then "d": the click lands before "u".
    click(&mut app, (column + 2, row));
    press(&mut app, KeyCode::Char('X'));
    assert_eq!(listing(&mut app).search.as_deref(), Some("dXune"));

    // The books stay clickable while searching.
    click_on(&mut app, "Gamma");
    assert!(matches!(app.mode, Mode::Search(_)));
    assert_eq!(app.selected, Some(2));
}

#[test]
fn test_click_on_a_form_field_focuses_it_and_places_the_cursor() {
    let mut app = loaded();
    app.on_response(Response::Book {
        book: Box::new(book(1)),
        cover: None,
    });
    press(&mut app, KeyCode::Char('e'));
    assert!(matches!(app.mode, Mode::Edit(_)));

    // On the label: focused, the cursor where it was (the end).
    let (column, row) = find(&app, "Publisher  Ace");
    click(&mut app, (column, row));
    press(&mut app, KeyCode::Char('!'));
    // On the text: after the first character of the title.
    let (column, row) = find(&app, "*Title");
    click(&mut app, (column + LABEL_WIDTH + 1, row));
    press(&mut app, KeyCode::Char('X'));

    click_on(&mut app, "Enter save");
    let requests = app.take_requests();
    let [Request::Save { metadata, .. }] = requests.as_slice() else {
        panic!("expected a save, got {requests:?}");
    };
    assert_eq!(metadata.title.as_deref(), Some("BXook 1"));
    assert_eq!(metadata.publisher.as_deref(), Some("Ace!"));
}

#[test]
fn test_bulk_form_fields_take_clicks() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Char('e'));
    app.take_requests();
    app.on_response(Response::MarkedBooks(vec![book(1), book(2)]));
    assert!(matches!(app.mode, Mode::BulkEdit(_)));
    // Both books have the publisher "Ace": the field shows it.
    let (column, row) = find(&app, "Publisher  Ace");
    // The label starts one cell before its text: the click is on "A".
    click(&mut app, (column - 1 + LABEL_WIDTH, row));
    press(&mut app, KeyCode::Char('_'));
    press(&mut app, KeyCode::Enter);
    let requests = app.take_requests();
    let [Request::BulkEdit { edit, .. }] = requests.as_slice() else {
        panic!("expected a bulk edit, got {requests:?}");
    };
    assert_eq!(edit.publisher, Edit::Set("_Ace".into()));
}

#[test]
fn test_import_dialog_clicks_choose_a_completion_and_move_the_cursor() {
    let mut app = loaded();
    app.mode = Mode::Import {
        input: Input::new("/books/du"),
        candidates: vec!["dune.epub".into(), "dune2/".into()],
    };
    click_on(&mut app, "dune2/");
    let Mode::Import { input, candidates } = &app.mode else {
        panic!("the import dialog");
    };
    assert_eq!(input.value(), "/books/dune2/");
    assert!(candidates.is_empty());

    let (column, row) = find(&app, "> /books/dune2/");
    click(&mut app, (column + 2, row));
    press(&mut app, KeyCode::Char('~'));
    let Mode::Import { input, .. } = &app.mode else {
        panic!("the import dialog");
    };
    assert_eq!(input.value(), "~/books/dune2/");
}

#[test]
fn test_candidates_are_highlighted_and_applied_with_a_double_click() {
    let mut app = picker();
    app.take_requests();
    let selected = |app: &App| match &app.mode {
        Mode::Fetch(panel) => panel.selected,
        other => panic!("expected the picker, got {other:?}"),
    };
    // Ranked second, without a cover to ask for.
    let (column, row) = find(&app, "Dune Messiah");
    click(&mut app, (column, row));
    assert_eq!(selected(&app), 1);
    assert!(app.take_requests().is_empty());
    wheel(&mut app, false);
    assert_eq!(selected(&app), 0, "the wheel moves like ↑");
    // A click below the candidates changes nothing.
    click(&mut app, (column, row + 1));
    assert_eq!(selected(&app), 0);

    // The certain "Dune", first: a double click applies it.
    click(&mut app, (column, row - 1));
    click(&mut app, (column, row - 1));
    let requests = app.take_requests();
    assert!(
        matches!(requests.as_slice(), [Request::ApplyMatch { .. }]),
        "{requests:?}"
    );
    assert!(matches!(app.mode, Mode::Browse));
}

#[test]
fn test_duplicate_groups_and_copies_take_clicks() {
    let mut app = duplicates_tests::panel();
    click_on(&mut app, "Book 3");
    let (column, row) = find(&app, "Book 4");
    click(&mut app, (column, row));
    let current = |app: &App| match &app.mode {
        Mode::Duplicates(panel) => {
            let entry = panel.current().unwrap();
            (panel.selected, entry.cursor, entry.keep)
        }
        other => panic!("expected the panel, got {other:?}"),
    };
    assert_eq!(current(&app), (1, 1, 0));
    click(&mut app, (column, row));
    assert_eq!(current(&app), (1, 1, 1), "a double click keeps the copy");
    wheel(&mut app, false);
    assert_eq!(current(&app).0, 0, "the wheel moves through the groups");
}

#[test]
fn test_send_dialog_rows_choose_the_reader_and_lines_toggle_options() {
    let mut app = send_dialog();
    estimate_request(&mut app);
    let kindle = find(&app, "Kindle (kindle)");
    click(&mut app, kindle);
    let (_, device, _) = estimate_request(&mut app);
    assert_eq!(device.label, "Kindle");
    wheel(&mut app, true);
    assert!(
        app.take_requests().is_empty(),
        "the wheel changes no reader"
    );

    click_on(&mut app, "optimise images");
    let (_, _, options) = estimate_request(&mut app);
    assert_ne!(options.optimise, SendOptions::default().optimise);

    click(&mut app, kindle);
    click(&mut app, kindle);
    let requests = app.take_requests();
    assert!(
        matches!(requests.as_slice(), [Request::Send { .. }]),
        "a double click sends: {requests:?}"
    );
}

#[test]
fn test_image_rows_highlight_and_their_checkboxes_toggle() {
    let mut app = send_dialog();
    estimate_request(&mut app);
    click_on(&mut app, "choose images");
    assert_eq!(app.take_requests(), [Request::BookImages(BookId(1))]);
    app.on_response(Response::BookImages {
        id: BookId(1),
        images: Ok(plates()),
    });
    thumbnail_request(&mut app);

    let (column, row) = find(&app, "plate2.png");
    click(&mut app, (column, row));
    assert_eq!(thumbnail_request(&mut app), "OEBPS/images/plate2.png");
    let choice = |app: &App| match &app.mode {
        Mode::Send(dialog) => dialog.options.images.clone(),
        other => panic!("expected the send dialog, got {other:?}"),
    };
    assert_eq!(choice(&app), ImageChoice::All, "the name only highlights");

    // "▌[x] plate2.png": the checkbox starts the row.
    click(&mut app, (column - 3, row));
    assert_ne!(choice(&app), ImageChoice::All);
    let requests = app.take_requests();
    assert!(
        requests
            .iter()
            .any(|request| matches!(request, Request::Estimate { .. })),
        "the estimate follows: {requests:?}"
    );
    wheel(&mut app, false);
    assert_eq!(thumbnail_request(&mut app), "OEBPS/images/plate1.png");
}

#[test]
fn test_device_panel_rows_select_the_copy() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('P'));
    let kobo = device("KOBOeReader", "kobo");
    app.on_response(Response::Devices(vec![kobo.clone()]));
    app.on_response(Response::DeviceBooks {
        device: kobo.key,
        copies: vec![copy(1, "Alpha"), copy(2, "Beta"), copy(3, "Gamma")],
        free: None,
    });
    app.take_requests();
    let selected = |app: &App| match &app.mode {
        Mode::Devices(panel) => panel.selected,
        other => panic!("expected the device panel, got {other:?}"),
    };
    click_on(&mut app, "Books/Beta.epub");
    assert_eq!(selected(&app), 1);
    wheel(&mut app, true);
    assert_eq!(selected(&app), 2);
    click_on(&mut app, "d delete from the e-reader");
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::RemoveFromDevice { id: BookId(3), .. }]
    ));
}

#[test]
fn test_click_in_the_rename_folder_moves_the_cursor() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('R'));
    app.take_requests();
    app.on_response(super::bulk_tests::plan(&[1], 1, 1, None));
    type_text(&mut app, "/srv/books");
    let (column, row) = find(&app, "> /srv/books");
    // The prompt is two cells wide: the click lands before "srv".
    click(&mut app, (column + 3, row));
    type_text(&mut app, "x");
    wheel(&mut app, true);
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.take_requests(),
        [Request::PlanRenames {
            ids: vec![BookId(1)],
            folder: Some(std::path::PathBuf::from("/xsrv/books")),
        }]
    );
}
