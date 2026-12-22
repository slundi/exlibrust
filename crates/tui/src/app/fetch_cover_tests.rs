//! Tests of covers in the candidate picker: added on apply when the book has
//! none, `c` for the highlighted candidate's, and the answers.

use exlibrust_core::FieldSet;

use super::{
    fetch_tests::{candidate, found, panel, status, target},
    update_tests::{loaded, press, screen},
    *,
};
use crate::worker::FetchCounts;

/// The picker on book 1, which has no cover: the certain "Dune" has none,
/// an agreeing copy from Google Books has one.
fn without_cover() -> App {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('f'));
    let mut answer = found(
        1,
        vec![
            candidate("openlibrary", "Dune", false),
            candidate("googlebooks", "Dune", true),
            candidate("openlibrary", "Children of Dune", false),
        ],
    );
    answer.has_cover = false;
    app.on_response(Response::Candidates(answer));
    app.take_requests();
    app
}

#[test]
fn test_apply_adds_the_cover_of_an_agreeing_candidate() {
    let mut app = without_cover();
    let shown = screen(&app, 120, 30);
    assert!(shown.contains("Cover     from Google Books •"), "{shown}");
    press(&mut app, KeyCode::Enter);
    let requests = app.take_requests();
    let [Request::ApplyMatch { id, cover, .. }] = requests.as_slice() else {
        panic!("expected the match, got {requests:?}");
    };
    assert_eq!(*id, BookId(1));
    let cover = cover.as_ref().expect("the book has no cover");
    assert_eq!(cover.provider, "googlebooks");
    assert!(cover.cover_url.is_some());

    app.on_response(Response::MatchApplied {
        id: BookId(1),
        changed: FieldSet::SYNOPSIS | FieldSet::SERIES,
        cover: Some(Ok(())),
    });
    assert_eq!(status(&app), "Metadata updated (2 fields), cover added");
}

#[test]
fn test_a_missing_cover_alone_is_worth_applying() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('f'));
    let mut same = candidate("openlibrary", "Dune", true);
    same.metadata = target(Some("Dune")).metadata;
    let mut answer = found(1, vec![same]);
    answer.has_cover = false;
    app.on_response(Response::Candidates(answer));
    app.take_requests();
    let shown = screen(&app, 120, 30);
    assert!(!shown.contains("Nothing to change."), "{shown}");
    assert!(shown.contains("Cover     from OpenLibrary •"), "{shown}");

    press(&mut app, KeyCode::Enter);
    let requests = app.take_requests();
    assert!(
        matches!(
            requests.as_slice(),
            [Request::ApplyMatch { cover: Some(_), .. }]
        ),
        "{requests:?}"
    );
    app.on_response(Response::MatchApplied {
        id: BookId(1),
        changed: FieldSet::EMPTY,
        cover: Some(Ok(())),
    });
    assert_eq!(status(&app), "Cover added");
}

#[test]
fn test_cover_failures_are_errors() {
    let mut app = without_cover();
    app.on_response(Response::MatchApplied {
        id: BookId(1),
        changed: FieldSet::TITLE,
        cover: Some(Err("googlebooks: HTTP 404".into())),
    });
    assert_eq!(
        status(&app),
        "Metadata updated (1 field); cannot add the cover: googlebooks: HTTP 404"
    );
    assert!(app.status.as_ref().unwrap().error);
    app.on_response(Response::MatchApplied {
        id: BookId(1),
        changed: FieldSet::EMPTY,
        cover: Some(Err("offline".into())),
    });
    assert_eq!(status(&app), "Cannot add the cover: offline");
}

#[test]
fn test_c_uses_the_highlighted_cover_and_keeps_the_picker() {
    let mut app = without_cover();
    // The highlighted "Dune" from OpenLibrary has no cover of its own.
    press(&mut app, KeyCode::Char('c'));
    assert_eq!(status(&app), "This candidate has no cover");
    assert!(app.take_requests().is_empty());

    press(&mut app, KeyCode::Char('j'));
    app.take_requests();
    press(&mut app, KeyCode::Char('c'));
    assert_eq!(status(&app), "Applying the cover…");
    let requests = app.take_requests();
    let [Request::ApplyCover { id, candidate }] = requests.as_slice() else {
        panic!("expected the cover, got {requests:?}");
    };
    assert_eq!((*id, candidate.provider), (BookId(1), "googlebooks"));
    assert!(matches!(app.mode, Mode::Fetch(_)));
    assert!(screen(&app, 120, 30).contains("c use the cover"));

    app.on_response(Response::CoverApplied { id: BookId(1) });
    assert_eq!(status(&app), "Cover updated");
    assert_eq!(app.take_requests(), [Request::Book(BookId(1))]);
    // The book has a cover now: applying adds none.
    assert!(panel(&app).added_cover().is_none());
    assert!(!screen(&app, 120, 30).contains("Cover     from"));
    press(&mut app, KeyCode::Char('k'));
    press(&mut app, KeyCode::Enter);
    let requests = app.take_requests();
    assert!(
        matches!(
            requests.as_slice(),
            [Request::ApplyMatch { cover: None, .. }]
        ),
        "{requests:?}"
    );
}

#[test]
fn test_cover_answers_for_other_books_change_no_picker() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('f'));
    // Searching: no candidate, so no cover to use.
    press(&mut app, KeyCode::Char('c'));
    assert_eq!(app.take_requests(), [Request::FetchMetadata(BookId(1))]);
    app.on_response(Response::CoverApplied { id: BookId(2) });
    assert_eq!(status(&app), "Cover updated");
    assert!(app.take_requests().is_empty(), "book 2 is not shown");
}

#[test]
fn test_background_fetch_counts_the_covers() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Char('f'));
    press(&mut app, KeyCode::Char('y'));
    app.on_response(Response::FetchedMany(FetchCounts {
        updated: vec![BookId(2)],
        unchanged: 0,
        unsure: 0,
        covers: 1,
        failed: 0,
    }));
    assert_eq!(status(&app), "Updated 1 book, 1 cover added");
}
