//! Comic reader tests: manga order, spreads, fit, zoom, pan, thumbnails,
//! go to page, bookmarks.

use super::*;

fn view_request(reader: &mut Reader) -> PageView {
    let requests = reader.take_requests();
    let Some(Request::PageView(view)) = requests.last() else {
        panic!("expected a page view request: {requests:?}");
    };
    view.clone()
}

fn answer(reader: &mut Reader, shown: Vec<usize>, pan_step: (f32, f32)) {
    let generation = comic(reader).generation;
    reader.on_response(Response::PageView {
        book: BOOK,
        generation,
        shown,
        picture: Some(picture(20, 30)),
        pan_step,
    });
}

#[test]
fn test_comic_turns_pages_in_manga_order() {
    let mut reader = Reader::new(opened_comic(5, true), SCREEN, ReaderOptions::default());
    let view = view_request(&mut reader);
    assert_eq!(
        (view.pages, view.size, view.fit),
        (vec![0], (40, 9), Fit::Page)
    );
    assert!(view.right_to_left);
    press(&mut reader, KeyCode::Left);
    assert_eq!(view_request(&mut reader).pages, vec![1], "← goes forward");
    press(&mut reader, KeyCode::Right);
    assert_eq!(view_request(&mut reader).pages, vec![0]);
    press(&mut reader, KeyCode::Right);
    assert!(screen(&reader, 100, 10).contains("First page"));
    press(&mut reader, KeyCode::Char('r'));
    assert!(!view_request(&mut reader).right_to_left);
    press(&mut reader, KeyCode::Right);
    assert_eq!(view_request(&mut reader).pages, vec![1]);
    press(&mut reader, KeyCode::End);
    assert_eq!(view_request(&mut reader).pages, vec![4]);
    press(&mut reader, KeyCode::Char(' '));
    assert!(screen(&reader, 100, 10).contains("Last page"));
    press(&mut reader, KeyCode::Home);
    assert_eq!(view_request(&mut reader).pages, vec![0]);
}

#[test]
fn test_comic_spreads_skip_landscape_pairs() {
    let mut reader = Reader::new(opened_comic(6, false), SCREEN, ReaderOptions::default());
    reader.take_requests();
    press(&mut reader, KeyCode::Char('d'));
    assert_eq!(view_request(&mut reader).pages, vec![0], "cover alone");
    press(&mut reader, KeyCode::Char(' '));
    assert_eq!(view_request(&mut reader).pages, vec![1, 2]);
    answer(&mut reader, vec![1], (0.0, 0.0));
    assert!(screen(&reader, 100, 10).contains("page 2/6"));
    press(&mut reader, KeyCode::Char(' '));
    assert_eq!(
        view_request(&mut reader).pages,
        vec![2, 3],
        "pairs start after the landscape page"
    );
    answer(&mut reader, vec![2, 3], (0.0, 0.0));
    assert!(screen(&reader, 100, 10).contains("pages 3-4/6"));
    press(&mut reader, KeyCode::Char(' '));
    assert_eq!(view_request(&mut reader).pages, vec![4, 5]);
    press(&mut reader, KeyCode::Char(' '));
    assert!(screen(&reader, 100, 10).contains("Last page"));
    press(&mut reader, KeyCode::Backspace);
    assert_eq!(view_request(&mut reader).pages, vec![2, 3]);
    press(&mut reader, KeyCode::Char('d'));
    assert_eq!(
        view_request(&mut reader).pages,
        vec![2],
        "single pages again"
    );
}

#[test]
fn test_comic_fit_zoom_and_pan() {
    let mut reader = Reader::new(opened_comic(3, false), SCREEN, ReaderOptions::default());
    reader.take_requests();
    press(&mut reader, KeyCode::Char('f'));
    assert_eq!(view_request(&mut reader).fit, Fit::Width);
    answer(&mut reader, vec![0], (0.0, 0.6));
    press(&mut reader, KeyCode::Char('j'));
    assert!((view_request(&mut reader).pan.1 - 0.6).abs() < 1e-6);
    press(&mut reader, KeyCode::Char('j'));
    assert!((view_request(&mut reader).pan.1 - 1.0).abs() < 1e-6);
    press(&mut reader, KeyCode::Char('j'));
    let view = view_request(&mut reader);
    assert_eq!(
        (view.pages, view.pan),
        (vec![1], (0.0, 0.0)),
        "bottom: next page"
    );
    answer(&mut reader, vec![1], (0.0, 0.6));
    press(&mut reader, KeyCode::Char('k'));
    assert_eq!(
        view_request(&mut reader).pages,
        vec![0],
        "top: previous page"
    );
    press(&mut reader, KeyCode::Char('h'));
    assert!(screen(&reader, 100, 10).contains("Left edge"));
    press(&mut reader, KeyCode::Char('l'));
    assert!(screen(&reader, 100, 10).contains("Right edge"));

    press(&mut reader, KeyCode::Char('+'));
    assert_eq!(view_request(&mut reader).zoom, 125);
    answer(&mut reader, vec![0], (0.5, 0.5));
    assert!(screen(&reader, 100, 10).contains("125%"));
    press(&mut reader, KeyCode::Char('l'));
    assert!((view_request(&mut reader).pan.0 - 0.5).abs() < 1e-6);
    press(&mut reader, KeyCode::Char('h'));
    assert!(view_request(&mut reader).pan.0.abs() < 1e-6);
    press(&mut reader, KeyCode::Char('-'));
    assert_eq!(view_request(&mut reader).zoom, 100);
    press(&mut reader, KeyCode::Char('-'));
    assert_eq!(view_request(&mut reader).zoom, 100, "no zoom out below fit");
    press(&mut reader, KeyCode::Char('+'));
    press(&mut reader, KeyCode::Char('0'));
    assert_eq!(view_request(&mut reader).zoom, 100);
    press(&mut reader, KeyCode::Char('f'));
    press(&mut reader, KeyCode::Char('f'));
    assert_eq!(view_request(&mut reader).fit, Fit::Page);
}

#[test]
fn test_comic_views_thumbnails_and_go_to() {
    let mut reader = Reader::new(opened_comic(30, false), SCREEN, ReaderOptions::default());
    reader.take_requests();
    assert!(screen(&reader, 40, 10).contains("Loading…"));
    reader.on_response(Response::PageView {
        book: BOOK,
        generation: 0,
        shown: vec![0],
        picture: Some(picture(20, 30)),
        pan_step: (0.0, 0.0),
    });
    assert!(comic(&reader).picture.is_none(), "stale generation ignored");
    answer(&mut reader, vec![0], (0.0, 0.0));
    assert!(red_cells(&reader, 40, 10) > 0);
    let generation = comic(&reader).generation;
    reader.on_response(Response::PageView {
        book: BOOK,
        generation,
        shown: vec![0],
        picture: None,
        pan_step: (0.0, 0.0),
    });
    assert!(screen(&reader, 40, 10).contains("cannot be displayed"));

    press(&mut reader, KeyCode::Char('t'));
    let requests = reader.take_requests();
    assert_eq!(
        requests[1],
        Request::Thumbnails {
            pages: vec![0, 1, 2],
            size: (10, 6),
        }
    );
    let Request::PageView(view) = &requests[0] else {
        panic!("expected a page view");
    };
    assert_eq!(view.size, (40, 1), "strip takes rows");
    reader.on_response(Response::Thumbnail {
        book: BOOK,
        page: 1,
        picture: Some(picture(10, 15)),
    });
    reader.resize((40, 20));
    assert!(view_request(&mut reader).size == (40, 11));
    let rendered = screen(&reader, 40, 20);
    assert!(
        rendered.contains(" 1 ") && rendered.contains(" 3 "),
        "{rendered}"
    );

    press(&mut reader, KeyCode::Char('g'));
    type_text(&mut reader, "2x0");
    press(&mut reader, KeyCode::Enter);
    let requests = reader.take_requests();
    assert!(matches!(&requests[0], Request::PageView(view) if view.pages == vec![19]));
    assert_eq!(
        requests[1],
        Request::Thumbnails {
            pages: (18..21).collect(),
            size: (10, 6),
        }
    );
    press(&mut reader, KeyCode::Char('g'));
    type_text(&mut reader, "99");
    press(&mut reader, KeyCode::Enter);
    assert!(screen(&reader, 100, 20).contains("from 1 to 30"));
    assert!(screen(&reader, 100, 20).contains("Go to page"));
    press(&mut reader, KeyCode::Esc);
    press(&mut reader, KeyCode::Char('t'));
    assert!(view_request(&mut reader).size == (40, 19), "strip closed");
}

#[test]
fn test_comic_bookmarks_help_and_close() {
    let mut reader = Reader::new(opened_comic(10, false), SCREEN, ReaderOptions::default());
    press(&mut reader, KeyCode::Char(' '));
    reader.take_requests();
    press(&mut reader, KeyCode::Char('m'));
    assert!(matches!(
        reader.take_requests().as_slice(),
        [Request::AddBookmark { label, position, .. }]
            if label == "Page 2" && position.offset == 1
    ));
    press(&mut reader, KeyCode::Char('b'));
    assert!(screen(&reader, 100, 10).contains("No bookmarks"));
    reader.on_response(Response::Bookmarks {
        book: BOOK,
        bookmarks: vec![Bookmark {
            id: BookmarkId(3),
            position: Position {
                chapter: 0,
                offset: 7,
            },
            label: "Page 8".into(),
            created_at: 0,
        }],
    });
    reader.on_response(Response::Bookmarks {
        book: BookId(1),
        bookmarks: Vec::new(),
    });
    press(&mut reader, KeyCode::Char('b'));
    assert!(screen(&reader, 100, 10).contains("Page 8"));
    press(&mut reader, KeyCode::Enter);
    assert_eq!(view_request(&mut reader).pages, vec![7]);
    press(&mut reader, KeyCode::Char('?'));
    assert!(screen(&reader, 80, 20).contains("double pages"));
    press(&mut reader, KeyCode::Char('z'));
    assert!(reader.on_response(Response::Saved(BOOK)).is_some());
    assert!(matches!(
        reader.save_request(),
        Request::SaveProgress { position, fraction, .. }
            if position.offset == 7 && (fraction - 0.8).abs() < 1e-6
    ));
    let control_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(reader.on_key(control_c), Outcome::Stay);
    assert_eq!(press(&mut reader, KeyCode::Esc), Outcome::Close);
}
