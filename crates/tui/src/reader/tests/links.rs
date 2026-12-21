//! EPUB reader link tests: clicks, the link popup (follow, open, copy),
//! the list of links on screen, back from a followed link, the wheel.

use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

use super::*;
use crate::reader::links::LinkChoice;

const SITE: &str = "https://example.org/";

/// A paragraph of `(text, link)` parts.
fn linked(parts: &[(&str, Option<&str>)]) -> Block {
    let mut block = paragraph("");
    block.content = parts
        .iter()
        .map(|(text, link)| Inline {
            text: (*text).to_owned(),
            style: TextStyle::default(),
            link: link.map(str::to_owned),
        })
        .collect();
    block
}

/// Chapter 0 of 30 lines, the first two with links: to chapter 1, a web
/// page, an anchor of this chapter (block 10) and a file of the book.
fn reading_links() -> Reader {
    let mut reader = Reader::new(opened_epub(None), SCREEN, ReaderOptions::default());
    reader.take_requests();
    let mut content = chapter(30);
    content.document.blocks[0] = linked(&[
        ("See ", None),
        ("notes", Some("/c1.xhtml#n1")),
        (" or ", None),
        ("site", Some(SITE)),
    ]);
    content.document.blocks[1] = linked(&[
        ("Up", Some("#middle")),
        (" and ", None),
        ("pic", Some("/img.png")),
    ]);
    deliver(&mut reader, 0, content);
    reader
}

fn mouse(reader: &mut Reader, kind: MouseEventKind, (column, row): (u16, u16)) {
    reader.on_mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    });
}

fn click(reader: &mut Reader, cell: (u16, u16)) {
    mouse(reader, MouseEventKind::Down(MouseButton::Left), cell);
}

/// Clicks where `text` is drawn.
fn click_on(reader: &mut Reader, text: &str) {
    let cell = find(reader, text);
    click(reader, cell);
}

/// Screen cell (column, row) where `text` is drawn.
fn find(reader: &Reader, text: &str) -> (u16, u16) {
    let rendered = screen(reader, 40, 10);
    rendered
        .lines()
        .enumerate()
        .find_map(|(row, line)| {
            let column = line.find(text)?;
            let column = line[..column].chars().count();
            Some((u16::try_from(column).unwrap(), u16::try_from(row).unwrap()))
        })
        .unwrap_or_else(|| panic!("{text:?} not on screen:\n{rendered}"))
}

fn popup_choice(reader: &Reader) -> Option<&LinkChoice> {
    match &epub(reader).common.overlay {
        Overlay::Link { choice, .. } => Some(choice),
        _ => None,
    }
}

fn status(reader: &Reader) -> String {
    epub(reader)
        .common
        .status
        .as_ref()
        .map(|(text, _)| text.clone())
        .unwrap_or_default()
}

#[test]
fn test_click_follows_a_link_and_back_returns() {
    let mut reader = reading_links();
    click_on(&mut reader, "notes");
    assert_eq!(popup_choice(&reader).unwrap().href, "/c1.xhtml#n1");
    let rendered = screen(&reader, 40, 10);
    assert!(rendered.contains(" Link ") && rendered.contains("→ Part 2"));
    assert!(rendered.contains("Copy the text"));

    click_on(&mut reader, "Go to the link");
    assert!(popup_choice(&reader).is_none());
    assert_eq!(reader.take_requests()[0], Request::Chapter(1));
    assert_eq!(epub(&reader).back, [(0, 0)]);
    assert_eq!(status(&reader), "^o comes back here");
    deliver(&mut reader, 1, chapter(30));
    assert_eq!(epub(&reader).top, 0, "missing anchor: chapter start");

    // Back lands on the block it left, at the top of the screen.
    for _ in 0..3 {
        press(&mut reader, KeyCode::Char('j'));
    }
    click_on(&mut reader, "Line 4");
    assert!(popup_choice(&reader).is_none(), "plain text");
    reader.on_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL));
    assert_eq!(reader.take_requests()[0], Request::Chapter(0));
    assert!(epub(&reader).back.is_empty());
    deliver(&mut reader, 0, chapter(30));
    assert_eq!(epub(&reader).top, 0);
    reader.on_key(KeyEvent::new(KeyCode::Left, KeyModifiers::ALT));
    assert_eq!(status(&reader), "No link followed yet");
}

#[test]
fn test_back_returns_to_the_block_at_the_top() {
    let mut reader = reading_links();
    // Scrolled so that block 1 (row 2) is the top row, inside page 0.
    press(&mut reader, KeyCode::Char('j'));
    press(&mut reader, KeyCode::Char('j'));
    assert_eq!((epub(&reader).top, epub(&reader).page), (2, 0));
    // An anchor of the same chapter: no request.
    click_on(&mut reader, "Up");
    press(&mut reader, KeyCode::Enter);
    assert!(reader.take_requests().is_empty());
    assert_eq!(epub(&reader).page, 2, "anchor on block 10");
    assert_eq!(epub(&reader).back, [(0, 1)]);
    reader.on_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL));
    assert_eq!(epub(&reader).top, 2, "not snapped to the page start");
}

#[test]
fn test_back_history_is_bounded() {
    let mut reader = reading_links();
    for _ in 0..40 {
        press(&mut reader, KeyCode::Char('g'));
        click_on(&mut reader, "Up");
        press(&mut reader, KeyCode::Char('o'));
    }
    assert_eq!(epub(&reader).back.len(), 32);
}

#[test]
fn test_web_links_are_opened_or_copied() {
    let mut reader = reading_links();
    let site = find(&reader, "site");
    click(&mut reader, site);
    assert!(screen(&reader, 40, 10).contains(SITE));
    press(&mut reader, KeyCode::Char('o'));
    assert_eq!(reader.take_requests(), [Request::OpenUrl(SITE.into())]);
    assert_eq!(status(&reader), format!("Opening {SITE}"));

    click(&mut reader, site);
    press(&mut reader, KeyCode::Char('y'));
    assert_eq!(reader.take_requests(), [Request::Copy(SITE.into())]);
    assert_eq!(status(&reader), format!("Copied “{SITE}”"));

    click(&mut reader, site);
    press(&mut reader, KeyCode::Down);
    press(&mut reader, KeyCode::Enter);
    assert_eq!(reader.take_requests(), [Request::Copy(SITE.into())]);

    click(&mut reader, site);
    click_on(&mut reader, "Open in the browser");
    assert_eq!(reader.take_requests(), [Request::OpenUrl(SITE.into())]);

    click(&mut reader, site);
    press(&mut reader, KeyCode::Esc);
    assert!(popup_choice(&reader).is_none());
    assert!(reader.take_requests().is_empty());
}

#[test]
fn test_links_inside_the_book_copy_their_text() {
    let mut reader = reading_links();
    click_on(&mut reader, "notes");
    press(&mut reader, KeyCode::Char('c'));
    assert_eq!(reader.take_requests(), [Request::Copy("notes".into())]);

    // A file of the book: nowhere to go, only its address to copy.
    click_on(&mut reader, "pic");
    let rendered = screen(&reader, 40, 10);
    assert!(
        rendered.contains("/img.png (cannot be opened)"),
        "{rendered}"
    );
    assert!(!rendered.contains("Open in the browser"));
    press(&mut reader, KeyCode::Char('o'));
    assert!(popup_choice(&reader).is_some(), "nothing to open");
    press(&mut reader, KeyCode::Enter);
    assert_eq!(reader.take_requests(), [Request::Copy("/img.png".into())]);
}

#[test]
fn test_clicks_around_the_popup() {
    let mut reader = reading_links();
    let notes = find(&reader, "notes");
    click(&mut reader, notes);
    click_on(&mut reader, "→ Part 2");
    assert!(popup_choice(&reader).is_some(), "the header is no choice");
    click(&mut reader, (0, 0));
    assert!(popup_choice(&reader).is_none(), "outside: closed");
    assert!(reader.take_requests().is_empty());

    // Other popups are left to the keys.
    press(&mut reader, KeyCode::Char('?'));
    click(&mut reader, notes);
    assert!(matches!(epub(&reader).common.overlay, Overlay::Help));
}

#[test]
fn test_wheel_scrolls_while_reading() {
    let mut reader = reading_links();
    mouse(&mut reader, MouseEventKind::ScrollDown, (5, 5));
    mouse(&mut reader, MouseEventKind::ScrollDown, (5, 5));
    assert_eq!(epub(&reader).top, 2);
    mouse(&mut reader, MouseEventKind::ScrollUp, (5, 5));
    assert_eq!(epub(&reader).top, 1);
    mouse(&mut reader, MouseEventKind::Moved, (5, 5));
    mouse(
        &mut reader,
        MouseEventKind::Down(MouseButton::Right),
        (5, 5),
    );
    assert_eq!(epub(&reader).top, 1);

    press(&mut reader, KeyCode::Char('t'));
    mouse(&mut reader, MouseEventKind::ScrollDown, (5, 5));
    assert_eq!(epub(&reader).top, 1, "not under a popup");
}

#[test]
fn test_links_key_lists_the_links_on_screen() {
    let mut reader = reading_links();
    press(&mut reader, KeyCode::Char('f'));
    let Overlay::Links { links, .. } = &epub(&reader).common.overlay else {
        panic!("expected the list of links");
    };
    let texts: Vec<&str> = links.iter().map(|link| link.text.as_str()).collect();
    assert_eq!(texts, ["notes", "site", "Up", "pic"]);
    let rendered = screen(&reader, 60, 12);
    assert!(rendered.contains(" Links ") && rendered.contains("site https://"));
    press(&mut reader, KeyCode::Down);
    press(&mut reader, KeyCode::Enter);
    assert_eq!(popup_choice(&reader).unwrap().text, "site");
    press(&mut reader, KeyCode::Char('q'));

    press(&mut reader, KeyCode::Char('f'));
    press(&mut reader, KeyCode::Char('f'));
    assert!(matches!(epub(&reader).common.overlay, Overlay::None));

    // One link on screen: straight to its popup; none: a message.
    let mut reader = Reader::new(opened_epub(None), SCREEN, ReaderOptions::default());
    reader.take_requests();
    let mut content = chapter(30);
    content.document.blocks[0] = linked(&[("", Some("#middle"))]);
    deliver(&mut reader, 0, content);
    press(&mut reader, KeyCode::Char('f'));
    assert_eq!(
        status(&reader),
        "No links on this screen",
        "no text: no cell"
    );
    let mut content = chapter(30);
    content.document.blocks[0] = linked(&[("only", Some(SITE))]);
    deliver(&mut reader, 0, content);
    press(&mut reader, KeyCode::Char('f'));
    assert_eq!(popup_choice(&reader).unwrap().text, "only");
}

#[test]
fn test_links_without_text_and_comics() {
    let mut reader = reading_links();
    assert!(reader.wants_mouse());
    let Reader::Epub(inner) = &mut reader else {
        panic!("expected the EPUB reader");
    };
    // "Copy the text" selected on a link without text.
    inner.common.overlay = Overlay::Link {
        choice: LinkChoice {
            text: String::new(),
            href: "#x".into(),
            target: exlibrust_core::LinkTarget::Chapter {
                index: 0,
                fragment: None,
            },
        },
        selected: 1,
    };
    assert!(screen(&reader, 40, 10).contains("(link without text)"));
    press(&mut reader, KeyCode::Enter);
    assert_eq!(
        reader.take_requests(),
        [Request::Copy("#x".into())],
        "no text: the address"
    );

    let mut comic = Reader::new(opened_comic(3, false), SCREEN, ReaderOptions::default());
    comic.take_requests();
    assert!(!comic.wants_mouse());
    mouse(&mut comic, MouseEventKind::ScrollDown, (1, 1));
    assert!(comic.take_requests().is_empty());
}
