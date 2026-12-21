//! Reader tests: shared fixtures and helpers, list movement.

use std::collections::HashMap;

use exlibrust_core::{
    Block, BlockKind, BookId, Bookmark, BookmarkId, Chapter, Document, Inline, Position, Progress,
    ReaderOptions, SearchHit, TextStyle, TocEntry,
};
use ratatui::{
    Terminal,
    backend::TestBackend,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
};
use ratatui_image::{Resize, picker::Picker};

use super::*;
use crate::worker::{Fit, LoadedChapter, PageView, Picture};

const BOOK: BookId = BookId(7);
const SCREEN: (u16, u16) = (40, 10);

fn paragraph(text: &str) -> Block {
    Block {
        kind: BlockKind::Paragraph,
        content: vec![Inline {
            text: text.to_owned(),
            style: TextStyle::default(),
            link: None,
        }],
        list_depth: 0,
        quote_depth: 0,
    }
}

/// `count` one-line paragraphs ("Line 0" …), with anchor `middle` on the
/// tenth.
fn chapter(count: usize) -> Box<LoadedChapter> {
    Box::new(LoadedChapter {
        document: Document {
            blocks: (0..count)
                .map(|index| paragraph(&format!("Line {index}")))
                .collect(),
            anchors: HashMap::from([("middle".to_owned(), 10)]),
            truncated: false,
        },
        image_sizes: HashMap::new(),
    })
}

fn opened_epub(progress: Option<Position>) -> OpenedBook {
    let chapters = (0..3)
        .map(|index| Chapter {
            href: format!("/c{index}.xhtml"),
            title: Some(format!("Part {}", index + 1)),
            size: 100,
        })
        .collect();
    let toc = vec![
        TocEntry {
            label: "Part 1".into(),
            depth: 0,
            chapter: Some(0),
            fragment: None,
        },
        TocEntry {
            label: "Middle".into(),
            depth: 1,
            chapter: Some(0),
            fragment: Some("middle".into()),
        },
        TocEntry {
            label: "Part 2".into(),
            depth: 0,
            chapter: Some(1),
            fragment: None,
        },
        TocEntry {
            label: "Elsewhere".into(),
            depth: 0,
            chapter: None,
            fragment: None,
        },
    ];
    OpenedBook {
        id: BOOK,
        title: "Dune".into(),
        content: OpenedContent::Epub { chapters, toc },
        progress: progress.map(|position| Progress {
            position,
            fraction: 0.5,
            updated_at: 0,
        }),
        bookmarks: Vec::new(),
        font_size: (10, 20),
    }
}

fn opened_comic(pages: usize, right_to_left: bool) -> OpenedBook {
    OpenedBook {
        id: BOOK,
        title: "Akira".into(),
        content: OpenedContent::Comic {
            pages,
            right_to_left,
        },
        progress: None,
        bookmarks: Vec::new(),
        font_size: (10, 20),
    }
}

fn press(reader: &mut Reader, code: KeyCode) -> Outcome {
    reader.on_key(KeyEvent::from(code))
}

fn type_text(reader: &mut Reader, text: &str) {
    for character in text.chars() {
        press(reader, KeyCode::Char(character));
    }
}

fn epub(reader: &Reader) -> &EpubReader {
    match reader {
        Reader::Epub(reader) => reader,
        Reader::Comic(_) => panic!("expected the EPUB reader"),
    }
}

fn comic(reader: &Reader) -> &ComicReader {
    match reader {
        Reader::Comic(reader) => reader,
        Reader::Epub(_) => panic!("expected the comic reader"),
    }
}

fn deliver(reader: &mut Reader, index: usize, content: Box<LoadedChapter>) {
    assert!(
        reader
            .on_response(Response::Chapter {
                book: BOOK,
                index,
                chapter: content,
            })
            .is_none()
    );
}

/// EPUB reader on chapter 0 of 30 lines (`SCREEN`: 8 rows per page, so 4
/// lines and 4 blank rows per page).
fn reading() -> Reader {
    let mut reader = Reader::new(opened_epub(None), SCREEN, ReaderOptions::default());
    assert_eq!(reader.take_requests(), [Request::Chapter(0)]);
    deliver(&mut reader, 0, chapter(30));
    reader
}

fn screen(reader: &Reader, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| reader.render(frame)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    (0..height)
        .map(|row| {
            (0..width)
                .map(|column| buffer[(column, row)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn picture(width: u32, height: u32) -> Picture {
    let image = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        width,
        height,
        image::Rgb([250, 10, 10]),
    ));
    Picture(
        Picker::halfblocks()
            .new_protocol(image, ratatui::layout::Size::new(40, 20), Resize::Fit(None))
            .unwrap(),
    )
}

fn red_cells(reader: &Reader, width: u16, height: u16) -> usize {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| reader.render(frame)).unwrap();
    let red = ratatui::style::Color::Rgb(250, 10, 10);
    terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .filter(|cell| cell.bg == red || cell.fg == red)
        .count()
}

#[test]
fn test_list_movement_is_clamped() {
    assert_eq!(move_in_list(0, 3, KeyCode::Up), 0);
    assert_eq!(move_in_list(2, 3, KeyCode::Down), 2);
    assert_eq!(move_in_list(0, 30, KeyCode::PageDown), 10);
    assert_eq!(move_in_list(15, 30, KeyCode::PageUp), 5);
    assert_eq!(move_in_list(5, 30, KeyCode::Char('G')), 29);
    assert_eq!(move_in_list(5, 30, KeyCode::Home), 0);
    assert_eq!(move_in_list(5, 0, KeyCode::Char('x')), 5);
    assert_eq!(super::comic::spread_start(0), 0);
    assert_eq!(super::comic::spread_start(2), 1);
    assert_eq!(super::comic::spread_start(3), 3);
}

mod comic;
mod epub;
mod keymap;
mod layout;
mod links;
mod wrap;
