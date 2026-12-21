//! Opening, using and closing the reader from the library.

use exlibrust_core::{Chapter, Document, Position, ReaderOptions};
use ratatui::crossterm::event::KeyEvent;

use super::{
    update_tests::{book, loaded, press, screen},
    *,
};
use crate::worker::{LoadedChapter, OpenedBook, OpenedContent};

fn opened(id: i64) -> Box<OpenedBook> {
    Box::new(OpenedBook {
        id: BookId(id),
        title: "Alpha".into(),
        content: OpenedContent::Epub {
            chapters: vec![Chapter {
                href: "/c.xhtml".into(),
                title: Some("Opening".into()),
                size: 10,
            }],
            toc: Vec::new(),
        },
        progress: None,
        bookmarks: Vec::new(),
        font_size: (10, 20),
    })
}

/// The first book open in the reader, requests drained.
fn reading() -> App {
    let mut app = loaded();
    app.resize(100, 30);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.take_requests(), [Request::Open(BookId(1))]);
    assert!(screen(&app, 100, 30).contains("Opening Alpha…"));
    app.on_response(Response::Opened(opened(1)));
    assert!(matches!(app.mode, Mode::Reader(_)));
    assert_eq!(app.take_requests(), [Request::Chapter(0)]);
    app
}

#[test]
fn test_enter_opens_and_q_closes_the_reader() {
    let mut app = reading();
    assert!(screen(&app, 100, 30).contains("Chapter 1/1"));
    app.on_response(Response::Chapter {
        book: BookId(1),
        index: 0,
        chapter: Box::new(LoadedChapter {
            document: Document::default(),
            image_sizes: std::collections::HashMap::new(),
        }),
    });
    app.on_message(Message::Terminal(Event::Resize(60, 20)));
    assert_eq!(app.screen, (60, 20));
    app.on_response(Response::Failed("disk on fire".into()));
    assert!(
        screen(&app, 100, 30).contains("disk on fire"),
        "shown in the reader"
    );
    press(&mut app, KeyCode::Char('q'));
    assert!(matches!(app.mode, Mode::Browse) && !app.should_quit());
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Close { id: BookId(1), position, .. }] if *position == Position::default()
    ));
    // Late answers for the closed book change nothing.
    app.on_response(Response::Chapter {
        book: BookId(1),
        index: 0,
        chapter: Box::new(LoadedChapter {
            document: Document::default(),
            image_sizes: std::collections::HashMap::new(),
        }),
    });
    app.on_response(Response::Bookmarks {
        book: BookId(1),
        bookmarks: Vec::new(),
    });
    assert!(matches!(app.mode, Mode::Browse));
    assert!(app.take_requests().is_empty());
}

#[test]
fn test_quitting_from_the_reader_saves_the_position() {
    let mut app = reading();
    app.on_key_event(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(app.should_quit());
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::SaveProgress { id: BookId(1), .. }]
    ));

    let mut app = reading();
    app.on_message(Message::InputClosed);
    assert!(app.should_quit());
    assert_eq!(app.take_requests().len(), 1);
}

#[test]
fn test_opened_is_ignored_outside_the_library_view() {
    let mut app = loaded();
    app.on_response(Response::Book {
        book: Box::new(book(1)),
        cover: None,
    });
    press(&mut app, KeyCode::Char('e'));
    app.on_response(Response::Opened(opened(1)));
    assert!(matches!(app.mode, Mode::Edit(_)));

    let mut empty = App::default();
    press(&mut empty, KeyCode::Enter);
    assert_eq!(empty.take_requests(), [], "nothing to open");
}

#[test]
fn test_reader_options_and_first_size_are_used() {
    let mut app = loaded();
    app.set_reader_options(ReaderOptions {
        max_width: 30,
        margin: 0,
        ..ReaderOptions::default()
    });
    press(&mut app, KeyCode::Enter);
    app.on_response(Response::Opened(opened(1)));
    let Mode::Reader(reader) = &app.mode else {
        panic!("reader not open");
    };
    let rendered = screen(&app, 80, 24);
    assert!(rendered.contains("Alpha · Opening"), "{rendered}");
    assert!(rendered.contains("Loading…"));
    assert_eq!(reader.id(), BookId(1));
}

#[test]
fn test_mouse_is_wanted_while_reading_an_epub() {
    use exlibrust_core::{Block, BlockKind, Inline, TextStyle};
    use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    let click = |app: &mut App, (column, row): (u16, u16)| {
        app.on_message(Message::Terminal(Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })));
    };
    let mut app = loaded();
    assert!(
        !app.wants_mouse(),
        "the library keeps the terminal selection"
    );
    click(&mut app, (1, 1));
    assert!(app.take_requests().is_empty());

    let mut app = reading();
    assert!(app.wants_mouse());
    app.on_response(Response::Chapter {
        book: BookId(1),
        index: 0,
        chapter: Box::new(LoadedChapter {
            document: Document {
                blocks: vec![Block {
                    kind: BlockKind::Paragraph,
                    content: vec![Inline {
                        text: "website".into(),
                        style: TextStyle::default(),
                        link: Some("https://example.org/".into()),
                    }],
                    list_depth: 0,
                    quote_depth: 0,
                }],
                ..Document::default()
            },
            image_sizes: std::collections::HashMap::new(),
        }),
    });
    let rendered = screen(&app, 100, 30);
    let (row, line) = rendered
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("website"))
        .unwrap();
    let column = line.find("website").unwrap();
    click(
        &mut app,
        (u16::try_from(column).unwrap(), u16::try_from(row).unwrap()),
    );
    press(&mut app, KeyCode::Char('o'));
    assert_eq!(
        app.take_requests(),
        [Request::OpenUrl("https://example.org/".into())]
    );

    app.set_reader_options(ReaderOptions {
        mouse: false,
        ..ReaderOptions::default()
    });
    assert!(!app.wants_mouse(), "turned off in the configuration");
}
