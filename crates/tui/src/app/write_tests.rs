//! Tests of the write-back confirmation (`w`, and after saving an edit).

use std::path::PathBuf;

use exlibrust_core::BookFormat;

use super::{
    update_tests::{book, loaded, press, screen},
    *,
};

/// Book 1 with an existing EPUB file, managed or not.
fn epub_book(managed: bool) -> Book {
    let mut book = book(1);
    book.metadata.title = Some("Dune".into());
    book.files[0].missing = false;
    book.files[0].managed = managed;
    book
}

fn with_detail(book: Book) -> App {
    let mut app = loaded();
    app.on_response(Response::Book {
        book: Box::new(book),
        cover: None,
    });
    app
}

fn status(app: &App) -> &str {
    &app.status.as_ref().unwrap().text
}

#[test]
fn test_w_asks_before_writing_into_the_file() {
    let mut app = with_detail(epub_book(false));
    press(&mut app, KeyCode::Char('w'));
    let rendered = screen(&app, 100, 24);
    assert!(rendered.contains("Write metadata"));
    assert!(rendered.contains("Write the library metadata of “Dune” into its EPUB file?"));
    assert!(rendered.contains("/books/dune.epub"));
    assert!(rendered.contains("This changes your original file"));
    assert!(rendered.contains("y write into the file"), "key hints");

    press(&mut app, KeyCode::Char('x'));
    assert!(
        matches!(app.mode, Mode::ConfirmWrite { .. }),
        "other keys keep asking"
    );
    assert!(app.take_requests().is_empty());
    press(&mut app, KeyCode::Char('y'));
    assert!(matches!(app.mode, Mode::Browse));
    assert_eq!(app.take_requests(), [Request::WriteMetadata(BookId(1))]);
    assert_eq!(status(&app), "Writing the metadata into dune.epub…");

    app.on_response(Response::MetadataWritten {
        id: BookId(1),
        path: PathBuf::from("/books/dune.epub"),
    });
    assert_eq!(status(&app), "Metadata written into dune.epub");
    assert_eq!(
        app.take_requests(),
        [Request::Book(BookId(1))],
        "size and hash refreshed"
    );
    app.on_response(Response::MetadataWritten {
        id: BookId(2),
        path: PathBuf::from("/books/other.epub"),
    });
    assert!(app.take_requests().is_empty(), "not the selected book");
}

#[test]
fn test_saving_an_edit_offers_to_write_the_file() {
    let mut app = with_detail(epub_book(true));
    app.on_response(Response::Saved(BookId(1)));
    assert!(matches!(app.mode, Mode::ConfirmWrite { managed: true, .. }));
    let rendered = screen(&app, 100, 24);
    assert!(rendered.contains("Write metadata") && !rendered.contains("original file"));
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Browse));
    let requests = app.take_requests();
    assert!(
        !requests.contains(&Request::WriteMetadata(BookId(1))),
        "declined: {requests:?}"
    );

    press(&mut app, KeyCode::Char('?'));
    app.on_response(Response::Saved(BookId(1)));
    assert!(
        matches!(app.mode, Mode::Help),
        "another popup is not replaced"
    );
}

#[test]
fn test_books_that_cannot_be_written_are_explained() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('w'));
    assert_eq!(status(&app), "The book is still loading");

    let mut app = with_detail(book(1));
    press(&mut app, KeyCode::Char('w'));
    assert_eq!(status(&app), "The file of this book is missing");
    app.on_response(Response::Saved(BookId(1)));
    assert!(
        matches!(app.mode, Mode::Browse),
        "no popup after saving either"
    );

    let mut comic = epub_book(true);
    comic.files[0].format = BookFormat::Cbz;
    let mut app = with_detail(comic);
    press(&mut app, KeyCode::Char('w'));
    assert_eq!(status(&app), "Only EPUB files can hold the metadata");

    let mut empty = App::default();
    press(&mut empty, KeyCode::Char('w'));
    assert_eq!(status(&empty), "No book selected");

    let mut app = loaded();
    press(&mut app, KeyCode::Char('?'));
    assert!(screen(&app, 100, 24).contains("write the metadata into the EPUB file"));
}
