//! EPUB reader tests: pages, chapters, re-flow, contents, search,
//! bookmarks, images, line scrolling.

use super::*;
use crate::reader::{epub::Shown, layout::RowContent};

#[test]
fn test_epub_pages_and_chapters() {
    let mut reader = reading();
    let pages = epub(&reader).loaded.as_ref().unwrap().layout.page_count();
    assert!(pages > 3, "{pages}");
    assert!(screen(&reader, 40, 10).contains("Line 0"));

    press(&mut reader, KeyCode::Char(' '));
    assert_eq!(epub(&reader).page, 1);
    assert!(screen(&reader, 100, 10).contains("page 2/"));
    press(&mut reader, KeyCode::Left);
    assert_eq!(epub(&reader).page, 0);
    press(&mut reader, KeyCode::Left);
    assert!(screen(&reader, 100, 10).contains("Start of the book"));

    press(&mut reader, KeyCode::Char('G'));
    let requests = reader.take_requests();
    assert_eq!(requests[0], Request::Chapter(2));
    assert!(matches!(requests[1], Request::SaveProgress { position, .. }
        if position == Position { chapter: 2, offset: 0 }));
    assert!(screen(&reader, 40, 10).contains("Loading…"));
    press(&mut reader, KeyCode::Char(' '));
    assert!(
        reader.take_requests().is_empty(),
        "no turning while loading"
    );
    deliver(&mut reader, 2, chapter(30));
    assert_eq!(epub(&reader).page, pages - 1, "G opens on the last page");
    press(&mut reader, KeyCode::Char(' '));
    assert!(screen(&reader, 100, 10).contains("End of the book"));

    // Previous page at the start of a chapter: end of the one before.
    press(&mut reader, KeyCode::Char('['));
    reader.take_requests();
    deliver(&mut reader, 1, chapter(30));
    assert_eq!(epub(&reader).page, 0);
    press(&mut reader, KeyCode::PageUp);
    assert_eq!(reader.take_requests()[0], Request::Chapter(0));
    deliver(&mut reader, 0, chapter(30));
    assert_eq!(epub(&reader).page, pages - 1);
    press(&mut reader, KeyCode::Char('l'));
    assert_eq!(reader.take_requests()[0], Request::Chapter(1));
    press(&mut reader, KeyCode::Char(']'));
    assert_eq!(reader.take_requests()[0], Request::Chapter(2));
    press(&mut reader, KeyCode::Char('g'));
    assert_eq!(reader.take_requests()[0], Request::Chapter(0));
}

#[test]
fn test_epub_scrolls_line_by_line_and_turns_whole_pages() {
    let mut reader = reading();
    let second_page = epub(&reader).loaded.as_ref().unwrap().layout.page_start(1);
    press(&mut reader, KeyCode::Char('j'));
    press(&mut reader, KeyCode::Down);
    assert_eq!((epub(&reader).top, epub(&reader).page), (2, 0));
    let rendered = screen(&reader, 40, 10);
    assert!(!rendered.contains("Line 0") && rendered.contains("Line 4"));
    assert!(
        reader.take_requests().is_empty(),
        "same chapter: no request"
    );

    // A page turn from the middle of a page goes to the next page start…
    press(&mut reader, KeyCode::Char('l'));
    assert_eq!((epub(&reader).top, epub(&reader).page), (second_page, 1));
    // …scrolling up crosses back into the page before…
    press(&mut reader, KeyCode::Char('k'));
    assert_eq!(
        (epub(&reader).top, epub(&reader).page),
        (second_page - 1, 0)
    );
    // …and turning back from the middle of a page goes to its start.
    press(&mut reader, KeyCode::Right);
    press(&mut reader, KeyCode::Down);
    press(&mut reader, KeyCode::Char('h'));
    assert_eq!((epub(&reader).top, epub(&reader).page), (second_page, 1));
    press(&mut reader, KeyCode::Left);
    assert_eq!(epub(&reader).top, 0);
    press(&mut reader, KeyCode::Up);
    assert!(screen(&reader, 100, 10).contains("Start of the book"));
    assert_eq!(epub(&reader).position().0, Position::default());
}

#[test]
fn test_epub_scrolling_crosses_chapters() {
    let mut reader = Reader::new(opened_epub(None), SCREEN, ReaderOptions::default());
    reader.take_requests();
    deliver(&mut reader, 0, chapter(2));
    press(&mut reader, KeyCode::Char('j'));
    assert_eq!(
        reader.take_requests()[0],
        Request::Chapter(1),
        "the whole chapter is shown: the next one"
    );
    deliver(&mut reader, 1, chapter(30));
    assert_eq!(epub(&reader).top, 0);
    for _ in 0..3 {
        press(&mut reader, KeyCode::Char('j'));
    }
    assert_eq!(epub(&reader).top, 3);
    for _ in 0..3 {
        press(&mut reader, KeyCode::Char('k'));
    }
    assert!(reader.take_requests().is_empty());
    press(&mut reader, KeyCode::Char('k'));
    assert_eq!(reader.take_requests()[0], Request::Chapter(0));
    deliver(&mut reader, 0, chapter(30));
    let current = epub(&reader);
    let layout = &current.loaded.as_ref().unwrap().layout;
    assert_eq!(
        current.top,
        layout.page_start(layout.page_count() - 1),
        "the previous chapter opens on its last page"
    );

    // Scrolling down to the last line, then into the next chapter.
    let mut presses = 0;
    while reader.take_requests().is_empty() {
        press(&mut reader, KeyCode::Char('j'));
        presses += 1;
        assert!(presses < 20, "never reached the next chapter");
    }
    assert!(screen(&reader, 40, 10).contains("Loading…"));
    press(&mut reader, KeyCode::Char('G'));
    reader.take_requests();
    deliver(&mut reader, 2, chapter(2));
    press(&mut reader, KeyCode::Char('j'));
    assert!(screen(&reader, 100, 10).contains("End of the book"));
}

#[test]
fn test_epub_page_separator_marks_page_ends() {
    let separator = "─".repeat(10);
    let mut reader = reading();
    for _ in 0..3 {
        press(&mut reader, KeyCode::Char('j'));
    }
    assert!(
        !screen(&reader, 40, 10).contains(&separator),
        "off by default"
    );

    let options = ReaderOptions {
        page_separator: true,
        ..ReaderOptions::default()
    };
    let mut reader = Reader::new(opened_epub(None), SCREEN, options);
    reader.take_requests();
    deliver(&mut reader, 0, chapter(30));
    assert!(
        !screen(&reader, 40, 10).contains(&separator),
        "not above the top row"
    );
    for _ in 0..3 {
        press(&mut reader, KeyCode::Char('j'));
    }
    let current = epub(&reader);
    let shown = current.shown();
    assert_eq!(shown.len(), usize::from(current.geometry().height));
    let at = shown
        .iter()
        .position(|row| matches!(row, Shown::Separator))
        .expect("a separator");
    let layout = &current.loaded.as_ref().unwrap().layout;
    assert_eq!(
        current.top + at,
        layout.page_start(1),
        "where page 2 starts"
    );
    let rendered = screen(&reader, 40, 10);
    let lines: Vec<&str> = rendered.lines().collect();
    let drawn = lines
        .iter()
        .position(|line| line.contains(&separator))
        .expect("a separator line");
    assert!(lines[drawn + 1].contains("Line 4"), "{rendered}");
}

#[test]
fn test_epub_images_cut_by_the_screen_show_a_placeholder() {
    let mut reader = Reader::new(opened_epub(None), SCREEN, ReaderOptions::default());
    reader.take_requests();
    let mut content = chapter(30);
    content.document.blocks.insert(
        6,
        Block {
            kind: BlockKind::Image {
                href: "/pic.png".into(),
                alt: String::new(),
            },
            content: Vec::new(),
            list_depth: 0,
            quote_depth: 0,
        },
    );
    content.image_sizes.insert("/pic.png".into(), (40, 40));
    deliver(&mut reader, 0, content);
    let rows = &epub(&reader).loaded.as_ref().unwrap().layout.rows;
    let image = rows
        .iter()
        .position(|row| matches!(row.content, RowContent::Image { .. }))
        .unwrap();
    let height = usize::from(epub(&reader).geometry().height);
    let placeholder = "scroll to see it whole";

    // Image top on the last screen row: its bottom is cut.
    while epub(&reader).top + height - 1 < image {
        press(&mut reader, KeyCode::Char('j'));
    }
    reader.take_requests();
    assert!(screen(&reader, 40, 10).contains(placeholder));
    // Fully visible: drawn (requested) once more.
    press(&mut reader, KeyCode::Char('j'));
    assert!(!screen(&reader, 40, 10).contains(placeholder));
    // Image top above the screen: its covered rows are cut.
    while epub(&reader).top <= image {
        press(&mut reader, KeyCode::Char('j'));
    }
    assert!(screen(&reader, 40, 10).contains(placeholder));
}

#[test]
fn test_epub_restores_position_and_ignores_stale_chapters() {
    let progress = Position {
        chapter: 1,
        offset: 13,
    };
    let mut reader = Reader::new(
        opened_epub(Some(progress)),
        SCREEN,
        ReaderOptions::default(),
    );
    assert_eq!(reader.take_requests(), [Request::Chapter(1)]);
    assert!(matches!(
        reader.save_request(),
        Request::SaveProgress { id: BOOK, position, fraction }
            if position == progress && (fraction - 1.0 / 3.0).abs() < 1e-6
    ));
    deliver(&mut reader, 0, chapter(30));
    assert!(epub(&reader).loaded.is_none(), "other chapter ignored");
    reader.on_response(Response::Chapter {
        book: BookId(1),
        index: 1,
        chapter: chapter(30),
    });
    assert!(epub(&reader).loaded.is_none(), "other book ignored");
    deliver(&mut reader, 1, chapter(30));
    assert_eq!(epub(&reader).page, 3, "block 13 is on the fourth page");
    let (position, fraction) = epub(&reader).position();
    assert_eq!(
        position,
        Position {
            chapter: 1,
            offset: 12
        }
    );
    assert!(fraction > 1.0 / 3.0 && fraction < 2.0 / 3.0);

    let beyond = Position {
        chapter: 9,
        offset: 0,
    };
    let mut reader = Reader::new(opened_epub(Some(beyond)), SCREEN, ReaderOptions::default());
    assert_eq!(reader.take_requests(), [Request::Chapter(0)]);
}

#[test]
fn test_epub_reflows_on_resize_and_width_keys() {
    let mut reader = reading();
    for _ in 0..3 {
        press(&mut reader, KeyCode::Char(' '));
    }
    let block = epub(&reader).position().0.offset;
    reader.resize((60, 20));
    let after = epub(&reader);
    assert_eq!(after.geometry().height, 18);
    assert!(
        after.position().0.offset <= block,
        "same text still visible"
    );
    let first = after.loaded.as_ref().unwrap().layout.page_rows(after.page);
    assert!(
        first
            .iter()
            .any(|row| row.block == usize::try_from(block).unwrap())
    );

    let width = |reader: &Reader| epub(reader).geometry().width;
    reader.resize((120, 20));
    assert_eq!(width(&reader), 80, "max width");
    press(&mut reader, KeyCode::Char('-'));
    assert_eq!(width(&reader), 70);
    press(&mut reader, KeyCode::Char('+'));
    press(&mut reader, KeyCode::Char('+'));
    assert_eq!(width(&reader), 90);
    reader.resize((30, 20));
    assert_eq!(width(&reader), 26, "margins kept on narrow screens");
}

#[test]
fn test_epub_table_of_contents() {
    let mut reader = reading();
    press(&mut reader, KeyCode::Char('t'));
    let rendered = screen(&reader, 40, 10);
    assert!(rendered.contains("Contents") && rendered.contains("  Middle"));
    press(&mut reader, KeyCode::Enter);
    assert!(reader.take_requests().is_empty(), "same chapter: no reload");
    assert_eq!(epub(&reader).page, 2, "anchor on block 10");

    press(&mut reader, KeyCode::Char('t'));
    press(&mut reader, KeyCode::Char('G'));
    press(&mut reader, KeyCode::Enter);
    assert!(screen(&reader, 100, 10).contains("points outside the book"));
    press(&mut reader, KeyCode::Char('t'));
    press(&mut reader, KeyCode::Char('j'));
    press(&mut reader, KeyCode::Enter);
    assert_eq!(reader.take_requests()[0], Request::Chapter(1));
    press(&mut reader, KeyCode::Char('t'));
    press(&mut reader, KeyCode::Esc);
    assert!(matches!(epub(&reader).common.overlay, Overlay::None));
}

#[test]
fn test_epub_search_and_highlight() {
    let mut reader = reading();
    press(&mut reader, KeyCode::Char('n'));
    assert!(screen(&reader, 100, 10).contains("No search yet"));
    press(&mut reader, KeyCode::Char('/'));
    press(&mut reader, KeyCode::Enter);
    assert!(matches!(
        epub(&reader).common.overlay,
        Overlay::SearchInput(_)
    ));
    type_text(&mut reader, "line 2");
    assert!(screen(&reader, 40, 10).contains("/line 2"));
    press(&mut reader, KeyCode::Enter);
    assert_eq!(reader.take_requests(), [Request::Search("line 2".into())]);

    let hit = |chapter, block| SearchHit {
        chapter,
        block,
        snippet: format!("Line {block}"),
    };
    reader.on_response(Response::SearchResults {
        book: BOOK,
        query: "line 2".into(),
        hits: vec![hit(0, 2), hit(0, 20), hit(1, 2)],
    });
    assert!(screen(&reader, 100, 10).contains("Search results"));
    press(&mut reader, KeyCode::Down);
    press(&mut reader, KeyCode::Enter);
    let current = epub(&reader);
    assert_eq!((current.page, current.highlight), (5, Some((0, 20))));
    assert!(screen(&reader, 40, 10).contains("▌"), "highlight marker");
    press(&mut reader, KeyCode::Char('n'));
    assert_eq!(reader.take_requests()[0], Request::Chapter(1));
    press(&mut reader, KeyCode::Char('N'));
    assert_eq!(reader.take_requests()[0], Request::Chapter(0));

    reader.on_response(Response::SearchResults {
        book: BOOK,
        query: "zz".into(),
        hits: Vec::new(),
    });
    assert!(screen(&reader, 100, 10).contains("“zz” not found"));
    press(&mut reader, KeyCode::Char('n'));
    assert!(matches!(epub(&reader).common.status, Some((_, true))));
}

#[test]
fn test_bookmarks_are_added_listed_removed_and_followed() {
    let mut reader = reading();
    press(&mut reader, KeyCode::Char('b'));
    assert!(screen(&reader, 100, 10).contains("No bookmarks"));
    press(&mut reader, KeyCode::Char(' '));
    press(&mut reader, KeyCode::Char('m'));
    let requests = reader.take_requests();
    let [
        Request::AddBookmark {
            position, label, ..
        },
    ] = requests.as_slice()
    else {
        panic!("expected a bookmark request");
    };
    assert_eq!(
        *position,
        Position {
            chapter: 0,
            offset: 4
        }
    );
    assert_eq!(label, "Part 1 · Line 4");

    let bookmark = |id, chapter, label: &str| Bookmark {
        id: BookmarkId(id),
        position: Position { chapter, offset: 4 },
        label: label.into(),
        created_at: 0,
    };
    assert!(
        reader
            .on_response(Response::Bookmarks {
                book: BOOK,
                bookmarks: vec![bookmark(1, 0, "first"), bookmark(2, 2, "second")],
            })
            .is_none()
    );
    press(&mut reader, KeyCode::Char('b'));
    assert!(screen(&reader, 100, 10).contains("second"));
    press(&mut reader, KeyCode::Char('d'));
    assert_eq!(
        reader.take_requests(),
        [Request::RemoveBookmark {
            id: BOOK,
            bookmark: BookmarkId(1),
        }]
    );
    press(&mut reader, KeyCode::Enter);
    assert_eq!(reader.take_requests()[0], Request::Chapter(2));
}

#[test]
fn test_epub_images_are_requested_and_drawn() {
    let mut reader = Reader::new(opened_epub(None), SCREEN, ReaderOptions::default());
    reader.take_requests();
    let mut content = chapter(1);
    content.document.blocks.push(Block {
        kind: BlockKind::Image {
            href: "/pic.png".into(),
            alt: String::new(),
        },
        content: Vec::new(),
        list_depth: 0,
        quote_depth: 0,
    });
    content.image_sizes.insert("/pic.png".into(), (40, 40));
    deliver(&mut reader, 0, content);
    let request = Request::EpubImage {
        href: "/pic.png".into(),
        size: (4, 2),
    };
    assert_eq!(reader.take_requests(), [request]);
    assert!(screen(&reader, 40, 10).contains("Loading image…"));
    reader.on_response(Response::EpubImage {
        book: BOOK,
        href: "/pic.png".into(),
        size: (4, 2),
        picture: Some(picture(40, 40)),
    });
    assert!(red_cells(&reader, 40, 10) > 0);
    reader.on_response(Response::EpubImage {
        book: BOOK,
        href: "/pic.png".into(),
        size: (4, 2),
        picture: None,
    });
    assert!(screen(&reader, 40, 10).contains("[image]"));
}

#[test]
fn test_epub_help_close_and_other_responses() {
    let mut reader = reading();
    press(&mut reader, KeyCode::Char('?'));
    assert!(screen(&reader, 80, 16).contains("Reader keys"));
    press(&mut reader, KeyCode::Char('x'));
    let rendered = screen(&reader, 100, 10);
    assert!(rendered.contains("Dune") && rendered.contains("Part 1"));
    assert!(rendered.contains("Chapter 1/3 · page 1/"));
    reader.error("broken");
    assert!(screen(&reader, 100, 10).contains("broken"));
    assert!(reader.on_response(Response::Saved(BOOK)).is_some());
    assert_eq!(reader.id(), BOOK);
    assert_eq!(press(&mut reader, KeyCode::Char('q')), Outcome::Close);
    assert!(matches!(
        reader.take_requests().as_slice(),
        [Request::Close { position, .. }] if *position == Position::default()
    ));
}
