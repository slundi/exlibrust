//! Tests of fetch metadata (`f`): the candidate picker (covers, preview,
//! apply) and the background fetch on marked books.

use exlibrust_core::{
    Candidate, FieldSet, MediaKind,
    matching::{MatchTarget, auto_pick, rank},
};

use super::{
    update_tests::{loaded, press, screen},
    *,
};
use crate::worker::{Candidates, FetchCounts};

pub(super) fn status(app: &App) -> &str {
    &app.status.as_ref().unwrap().text
}

pub(super) fn candidate(provider: &'static str, title: &str, cover: bool) -> Candidate {
    Candidate {
        provider,
        provider_id: title.into(),
        metadata: exlibrust_core::BookMetadata {
            title: Some(title.into()),
            authors: vec!["Frank Herbert".into()],
            synopsis: Some("<p>Set on <b>Arrakis</b>.</p>".into()),
            series: Some("Dune".into()),
            series_index: Some(1.0),
            year: Some(1965),
            ..Default::default()
        },
        cover_url: cover.then(|| format!("https://covers.example/{title}.jpg")),
    }
}

/// The book being matched: "Dune" by Frank Herbert, year 2000 locked.
pub(super) fn target(title: Option<&str>) -> MatchTarget {
    let metadata = exlibrust_core::BookMetadata {
        title: title.map(str::to_owned),
        authors: vec!["Frank Herbert".into()],
        year: Some(2000),
        ..Default::default()
    };
    MatchTarget::new(metadata, MediaKind::Book, None)
}

pub(super) fn found(id: i64, candidates: Vec<Candidate>) -> Box<Candidates> {
    let target = target(Some("Dune"));
    let ranked = rank(&target, candidates);
    let certain = auto_pick(&target, &ranked).is_some();
    Box::new(Candidates {
        id: BookId(id),
        target,
        has_cover: true,
        locked: FieldSet::YEAR,
        ranked,
        certain,
        failures: vec!["googlebooks: HTTP 429 Too Many Requests".into()],
    })
}

/// The picker open on book 1 with two candidates, the first certain.
pub(super) fn picker() -> App {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('f'));
    assert_eq!(app.take_requests(), [Request::FetchMetadata(BookId(1))]);
    app.on_response(Response::Candidates(found(
        1,
        vec![
            candidate("openlibrary", "Dune Messiah", false),
            candidate("openlibrary", "Dune", true),
        ],
    )));
    app
}

pub(super) fn panel(app: &App) -> &fetch::FetchPanel {
    match &app.mode {
        Mode::Fetch(panel) => panel,
        other => panic!("expected the picker, got {other:?}"),
    }
}

#[test]
fn test_f_opens_the_picker_and_asks_the_providers() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('f'));
    assert_eq!(app.take_requests(), [Request::FetchMetadata(BookId(1))]);
    let shown = screen(&app, 100, 20);
    assert!(shown.contains("Metadata for “Alpha”"), "{shown}");
    assert!(shown.contains("Asking the online databases…"), "{shown}");
    assert!(shown.contains("Enter apply"), "{shown}");

    let mut empty = App::new("/library".to_owned());
    empty.take_requests();
    press(&mut empty, KeyCode::Char('f'));
    assert_eq!(status(&empty), "No book selected");
    assert!(empty.take_requests().is_empty());
}

#[test]
fn test_candidates_show_best_first_with_the_preview() {
    let mut app = picker();
    let requests = app.take_requests();
    let [
        Request::CandidateCover {
            id,
            index,
            candidate,
            size,
        },
    ] = requests.as_slice()
    else {
        panic!("expected a cover request, got {requests:?}");
    };
    assert_eq!((*id, *index, *size), (BookId(1), 0, fetch::COVER));
    assert_eq!(candidate.metadata.title.as_deref(), Some("Dune"));

    let shown = screen(&app, 120, 30);
    for expected in [
        "Searched “Dune” by Frank Herbert",
        "googlebooks: HTTP 429 Too Many Requests",
        "2 candidates",
        "✓ 90% Dune (1965)",
        "Score 90% (title 100%, authors 100%",
        "Series    Dune #1 •",
        "Year      2000 (locked)",
        "Synopsis  new •",
        "Set on Arrakis.",
        "Drawing…",
    ] {
        assert!(shown.contains(expected), "{expected:?} in\n{shown}");
    }
}

#[test]
fn test_moving_asks_each_cover_once() {
    let mut app = picker();
    app.take_requests();
    // The second candidate has no cover: nothing to ask.
    press(&mut app, KeyCode::Char('j'));
    assert!(app.take_requests().is_empty());
    assert!(screen(&app, 120, 30).contains("No cover"));
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char('k'));
    assert_eq!(panel(&app).selected, 0);
    assert!(app.take_requests().is_empty(), "asked already");
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Home);
    assert_eq!(panel(&app).selected, 0);

    // A cover that cannot be drawn, then an answer for another book.
    app.on_response(Response::CandidateCover {
        id: BookId(1),
        index: 0,
        picture: None,
    });
    assert!(matches!(
        panel(&app).covers.get(&0),
        Some(fetch::CoverState::Missing)
    ));
    app.on_response(Response::CandidateCover {
        id: BookId(2),
        index: 1,
        picture: None,
    });
    assert!(matches!(
        panel(&app).covers.get(&1),
        Some(fetch::CoverState::Missing)
    ));
}

#[test]
fn test_enter_applies_the_combined_match() {
    let mut app = picker();
    app.take_requests();
    press(&mut app, KeyCode::Enter);
    let requests = app.take_requests();
    let [Request::ApplyMatch { id, metadata, .. }] = requests.as_slice() else {
        panic!("expected the match, got {requests:?}");
    };
    assert_eq!(*id, BookId(1));
    assert_eq!(metadata.synopsis.as_deref(), Some("Set on Arrakis."));
    assert_eq!(metadata.series.as_deref(), Some("Dune"));
    assert_eq!(status(&app), "Applying the match…");
    assert!(matches!(app.mode, Mode::Browse));

    app.on_response(Response::MatchApplied {
        id: BookId(1),
        changed: FieldSet::SYNOPSIS | FieldSet::SERIES,
        cover: None,
    });
    assert_eq!(status(&app), "Metadata updated (2 fields)");
    let requests = app.take_requests();
    assert!(matches!(requests[0], Request::Books { .. }), "{requests:?}");
    assert_eq!(requests[1], Request::Book(BookId(1)));
}

#[test]
fn test_match_applied_closes_an_open_picker() {
    let mut app = picker();
    app.on_response(Response::MatchApplied {
        id: BookId(1),
        changed: FieldSet::TITLE,
        cover: None,
    });
    assert!(matches!(app.mode, Mode::Browse));
    assert_eq!(status(&app), "Metadata updated (1 field)");
}

#[test]
fn test_nothing_to_change_keeps_the_picker() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('f'));
    let mut same = candidate("openlibrary", "Dune", false);
    same.metadata = target(Some("Dune")).metadata;
    app.on_response(Response::Candidates(found(1, vec![same])));
    app.take_requests();
    press(&mut app, KeyCode::Enter);
    assert!(app.take_requests().is_empty());
    assert!(status(&app).starts_with("Nothing to change"));
    assert!(screen(&app, 120, 30).contains("Nothing to change."));
    press(&mut app, KeyCode::Char('x'));
    assert!(matches!(app.mode, Mode::Fetch(_)));
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Browse));
}

#[test]
fn test_stale_and_failed_answers() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('f'));
    app.take_requests();
    // Another book's candidates are dropped; so is a cover meanwhile.
    app.on_response(Response::Candidates(found(
        2,
        vec![candidate("jikan", "Dune", true)],
    )));
    app.on_response(Response::CandidateCover {
        id: BookId(1),
        index: 0,
        picture: None,
    });
    assert!(panel(&app).found.is_none());
    assert!(panel(&app).covers.is_empty());
    // Enter and r do nothing while searching.
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('r'));
    assert!(app.take_requests().is_empty());

    app.on_response(Response::FetchFailed {
        id: BookId(1),
        message: "the library is busy".into(),
    });
    assert_eq!(status(&app), "Cannot fetch metadata: the library is busy");
    assert!(screen(&app, 100, 20).contains("The search failed: the library is busy"));
    press(&mut app, KeyCode::Char('r'));
    assert_eq!(app.take_requests(), [Request::FetchMetadata(BookId(1))]);
    assert!(panel(&app).failed.is_none());
    assert_eq!(panel(&app).title, "Alpha");
}

#[test]
fn test_empty_answers_say_why() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('f'));
    app.on_response(Response::Candidates(found(1, Vec::new())));
    assert!(screen(&app, 100, 20).contains("No candidates found."));
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.mode, Mode::Fetch(_)));

    let mut app = loaded();
    press(&mut app, KeyCode::Char('f'));
    let mut nothing = found(1, Vec::new());
    nothing.target = MatchTarget::new(Default::default(), MediaKind::Book, None);
    nothing.failures.clear();
    app.on_response(Response::Candidates(nothing));
    let shown = screen(&app, 100, 20);
    assert!(shown.contains("Nothing searched"), "{shown}");
    assert!(shown.contains("Nothing to search"), "{shown}");
}

#[test]
fn test_marked_books_are_fetched_in_the_background() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Char(' '));
    app.take_requests();
    press(&mut app, KeyCode::Char('f'));
    let shown = screen(&app, 100, 20);
    assert!(
        shown.contains("Fetch metadata online for 2 books?"),
        "{shown}"
    );
    assert!(
        shown.contains("Only certain matches are applied"),
        "{shown}"
    );
    press(&mut app, KeyCode::Char('x'));
    assert!(matches!(app.mode, Mode::ConfirmFetchMany { .. }));
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(
        app.take_requests(),
        [Request::FetchMany(vec![BookId(1), BookId(2)])]
    );
    press(&mut app, KeyCode::Char('f'));
    assert_eq!(
        status(&app),
        "Metadata is being fetched (progress in the status bar)"
    );

    app.status = None;
    app.on_response(Response::FetchProgress { done: 1, total: 2 });
    assert!(screen(&app, 100, 20).contains("Fetching metadata 1/2"));
    app.on_response(Response::FetchedMany(FetchCounts {
        updated: vec![BookId(1), BookId(3)],
        unchanged: 0,
        unsure: 1,
        covers: 0,
        failed: 0,
    }));
    assert_eq!(
        status(&app),
        "Updated 2 books, 1 without a certain match (press f on each to choose)"
    );
    assert!(app.fetching.is_none());
    // The updated EPUBs are offered to be written.
    let Mode::ConfirmWriteMany { ids } = &app.mode else {
        panic!("expected the write confirmation, got {:?}", app.mode);
    };
    assert_eq!(ids, &[BookId(1), BookId(3)]);
    let requests = app.take_requests();
    assert!(matches!(requests[0], Request::Books { .. }), "{requests:?}");
    assert_eq!(requests[1], Request::Book(BookId(3)));
}

#[test]
fn test_background_fetch_reports_failures_and_can_be_cancelled() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Char('f'));
    press(&mut app, KeyCode::Char('n'));
    assert!(matches!(app.mode, Mode::Browse));
    assert!(app.fetching.is_none());

    // A late progress report without a fetch running is ignored.
    app.on_response(Response::FetchProgress { done: 1, total: 2 });
    assert!(app.fetching.is_none());
    app.on_response(Response::FetchedMany(FetchCounts {
        updated: Vec::new(),
        unchanged: 2,
        unsure: 0,
        covers: 0,
        failed: 3,
    }));
    assert_eq!(
        status(&app),
        "Updated 0 books, 2 already up to date, 3 failed (see the log)"
    );
    assert!(app.status.as_ref().unwrap().error);
    assert!(matches!(app.mode, Mode::Browse));
}
