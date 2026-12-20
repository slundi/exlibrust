//! Rendering tests (`TestBackend`): table, detail pane, cover, dialogs.

use ratatui::{Terminal, backend::TestBackend};
use ratatui_image::picker::Picker;
use tokio::sync::mpsc::unbounded_channel;

use super::{
    update_tests::{book, loaded, press, screen, type_text},
    *,
};

#[test]
fn test_import_dialog_lists_candidates() {
    let mut app = loaded();
    app.mode = Mode::Import {
        input: Input::new("/books/"),
        candidates: (1..=10).map(|number| format!("vol{number}.cbz")).collect(),
    };
    let rendered = screen(&app, 100, 24);
    assert!(rendered.contains("Import a file or folder"));
    assert!(rendered.contains("> /books/"));
    assert!(rendered.contains("vol8.cbz") && !rendered.contains("vol9.cbz"));
    assert!(rendered.contains("… 2 more"));
    assert!(rendered.contains("Tab complete"));
    press(&mut app, KeyCode::Char('x'));
    let Mode::Import { candidates, .. } = &app.mode else {
        panic!("import dialog closed");
    };
    assert!(candidates.is_empty(), "typing hides stale candidates");
}

#[test]
fn test_table_and_detail_rendering() {
    let mut app = loaded();
    app.on_message(Message::Worker(Response::Book {
        book: Box::new(book(1)),
        cover: None,
    }));
    let rendered = screen(&app, 120, 30);
    assert!(rendered.contains("/library"), "{rendered}");
    assert!(rendered.contains("3 books · by title ▲"));
    assert!(rendered.contains("Title ▲"));
    assert!(rendered.contains("Saga #10"));
    assert!(rendered.contains("! Gamma"), "missing marker");
    assert!(rendered.contains("epub") && rendered.contains("en"));
    assert!(rendered.contains("Details"));
    assert!(rendered.contains("No cover"));
    assert!(rendered.contains("by Frank Herbert"));
    assert!(rendered.contains("Dune #1"));
    assert!(rendered.contains("manga"));
    assert!(rendered.contains("9780441013593"));
    assert!(rendered.contains("title, tags"), "locked fields");
    assert!(rendered.contains("/books/dune.epub (2.0 KiB) missing"));
    assert!(rendered.contains("More spice."), "{rendered}");
    assert!(app.page.get() > 0, "page size measured");

    let narrow = screen(&app, 60, 12);
    assert!(!narrow.contains("Details"), "no detail pane when narrow");

    press(&mut app, KeyCode::Char('j'));
    assert!(screen(&app, 120, 30).contains("Loading…"));
}

#[test]
fn test_search_without_results_says_so() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('/'));
    type_text(&mut app, "zz");
    press(&mut app, KeyCode::Enter);
    app.on_response(Response::Books {
        generation: app.generation,
        books: Vec::new(),
    });
    let rendered = screen(&app, 100, 12);
    assert!(rendered.contains("No book matches the search."));
    assert!(rendered.contains("Filter: zz"));
    assert!(!rendered.contains("Your library is empty."));
}

#[test]
fn test_cover_is_drawn_after_background_resize() {
    let mut app = loaded();
    let (sender, mut requests) = unbounded_channel();
    let picker = Picker::halfblocks();
    let image = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        40,
        60,
        image::Rgb([250, 10, 10]),
    ));
    let mut detail = book(1);
    detail.has_cover = true;
    app.on_response(Response::Book {
        book: Box::new(detail),
        cover: Some(ThreadProtocol::new(
            sender,
            Some(picker.new_resize_protocol(image)),
        )),
    });
    assert!(!screen(&app, 120, 30).contains("No cover"));
    let request = requests.try_recv().expect("rendering asks for a resize");
    app.on_message(Message::Worker(Response::Resized(
        request.resize_encode().unwrap(),
    )));
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    terminal.draw(|frame| app.view(frame)).unwrap();
    let red = ratatui::style::Color::Rgb(250, 10, 10);
    let drawn = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .filter(|cell| cell.bg == red)
        .count();
    assert!(drawn > 0, "half-block cover drawn");
    assert!(
        requests.try_recv().is_err(),
        "no second resize for the same area"
    );

    press(&mut app, KeyCode::Char('j'));
    assert!(
        app.cover.borrow().is_none(),
        "cover dropped with the selection"
    );
}

#[test]
fn test_detail_shows_the_year_and_its_lock() {
    let mut app = loaded();
    let mut dated = book(1);
    dated.metadata.year = Some(1965);
    dated.locked |= exlibrust_core::FieldSet::YEAR;
    app.on_message(Message::Worker(Response::Book {
        book: Box::new(dated),
        cover: None,
    }));
    let rendered = screen(&app, 120, 30);
    assert!(rendered.contains("1965"), "{rendered}");
    assert!(
        rendered.contains("title, year, tags"),
        "locked fields: {rendered}"
    );

    app.on_message(Message::Worker(Response::Book {
        book: Box::new(book(1)),
        cover: None,
    }));
    assert!(
        !screen(&app, 120, 30).contains("Year"),
        "no empty year line"
    );
}
