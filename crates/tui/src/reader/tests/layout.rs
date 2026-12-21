//! Chapter layout tests: rows, pagination, images, headings kept with
//! their text, row ↔ page ↔ block mapping.

use super::*;
use crate::reader::layout::{Geometry, Layout, RowContent};

const GEOMETRY: Geometry = Geometry {
    width: 20,
    height: 5,
    font: (10, 20),
};

fn block(kind: BlockKind, text: &str) -> Block {
    Block {
        kind,
        content: vec![Inline {
            text: text.to_owned(),
            style: TextStyle::default(),
            link: None,
        }],
        list_depth: 0,
        quote_depth: 0,
    }
}

fn document(blocks: Vec<Block>) -> Document {
    Document {
        blocks,
        ..Document::default()
    }
}

fn page_texts(layout: &Layout, page: usize) -> Vec<String> {
    layout
        .page_rows(page)
        .iter()
        .map(|row| match &row.content {
            RowContent::Text(line) => line.to_string(),
            RowContent::Image { href, size } => format!("<{href} {}x{}>", size.0, size.1),
            RowContent::Covered => "^".to_owned(),
            RowContent::Blank => String::new(),
        })
        .collect()
}

#[test]
fn test_paragraphs_are_separated_and_paginated() {
    let layout = Layout::new(
        &document(vec![
            block(BlockKind::Paragraph, "one two three four five six"),
            block(BlockKind::Paragraph, "seven"),
            block(BlockKind::Paragraph, "eight"),
        ]),
        &HashMap::new(),
        GEOMETRY,
    );
    assert_eq!(
        page_texts(&layout, 0),
        ["one two three four", "five six", "", "seven", ""]
    );
    assert_eq!(page_texts(&layout, 1), ["eight"], "no leading blank row");
    assert_eq!(layout.page_count(), 2);
    assert_eq!(layout.first_block(1), 2);
    assert_eq!(layout.page_of_block(1), 0);
    assert_eq!(layout.page_of_block(2), 1);
    assert_eq!(layout.page_of_block(99), 1);
    assert!(layout.page_rows(5).is_empty());
}

#[test]
fn test_heading_is_kept_with_the_next_line() {
    let layout = Layout::new(
        &document(vec![
            block(BlockKind::Paragraph, "a"),
            block(BlockKind::Paragraph, "b"),
            block(BlockKind::Heading(2), "Title"),
            block(BlockKind::Paragraph, "body"),
        ]),
        &HashMap::new(),
        GEOMETRY,
    );
    assert_eq!(page_texts(&layout, 0), ["a", "", "b", ""]);
    assert_eq!(page_texts(&layout, 1), ["Title", "", "body"]);
}

#[test]
fn test_images_are_sized_and_never_split() {
    let image = Block {
        kind: BlockKind::Image {
            href: "/i.png".into(),
            alt: String::new(),
        },
        content: Vec::new(),
        list_depth: 0,
        quote_depth: 0,
    };
    let sizes = HashMap::from([("/i.png".to_owned(), (100, 60))]);
    let layout = Layout::new(
        &document(vec![
            block(BlockKind::Paragraph, "a"),
            block(BlockKind::Paragraph, "b"),
            image.clone(),
        ]),
        &sizes,
        GEOMETRY,
    );
    assert_eq!(page_texts(&layout, 1), ["</i.png 10x3>", "^", "^"]);

    let huge = HashMap::from([("/i.png".to_owned(), (4000, 1000))]);
    let layout = Layout::new(&document(vec![image.clone()]), &huge, GEOMETRY);
    assert_eq!(
        page_texts(&layout, 0)[0],
        "</i.png 20x3>",
        "fits the column"
    );

    let layout = Layout::new(&document(vec![image]), &HashMap::new(), GEOMETRY);
    assert_eq!(page_texts(&layout, 0), ["[image]"]);
}

#[test]
fn test_lists_quotes_rules_and_code() {
    let mut first = block(
        BlockKind::ListItem {
            marker: Some("1.".into()),
        },
        "first item text",
    );
    first.list_depth = 1;
    let mut nested = block(
        BlockKind::ListItem {
            marker: Some("◦".into()),
        },
        "nested",
    );
    nested.list_depth = 2;
    let mut quote = block(BlockKind::Paragraph, "quoted");
    quote.quote_depth = 2;
    let layout = Layout::new(
        &document(vec![
            first,
            nested,
            quote,
            block(BlockKind::Rule, ""),
            block(BlockKind::Preformatted, "x  y"),
        ]),
        &HashMap::new(),
        Geometry {
            height: 20,
            ..GEOMETRY
        },
    );
    assert_eq!(
        page_texts(&layout, 0),
        [
            "1. first item text",
            "  ◦ nested",
            "",
            "│ │ quoted",
            "",
            "────────────────────",
            "",
            "x  y"
        ]
    );
}

#[test]
fn test_rows_map_to_pages_and_blocks() {
    let layout = Layout::new(
        &document(vec![
            block(BlockKind::Paragraph, "one two three four five six"),
            block(BlockKind::Paragraph, "seven"),
            block(BlockKind::Paragraph, "eight"),
        ]),
        &HashMap::new(),
        GEOMETRY,
    );
    // Rows: one…, five six, blank, seven, blank | eight.
    assert_eq!(layout.pages, [0, 5]);
    assert_eq!(layout.page_of_row(4), 0);
    assert_eq!(layout.page_of_row(5), 1);
    assert_eq!(layout.page_of_row(99), 1);
    assert_eq!((layout.page_start(1), layout.page_start(7)), (5, 0));
    assert_eq!(layout.row_of_block(1), 3);
    assert_eq!(layout.row_of_block(9), 5, "past the end: last row");
    assert!(layout.starts_page(5) && !layout.starts_page(3));
    assert_eq!((layout.block_of_row(5), layout.block_of_row(50)), (2, 0));
}

#[test]
fn test_empty_document_has_one_empty_page() {
    let layout = Layout::new(&Document::default(), &HashMap::new(), GEOMETRY);
    assert_eq!(layout.page_count(), 1);
    assert!(layout.page_rows(0).is_empty());
    assert_eq!(layout.first_block(0), 0);
    assert_eq!(layout.page_of_block(3), 0);
}

#[test]
fn test_links_are_collected_and_found_under_the_cursor() {
    let inline = |text: &str, link: Option<&str>| Inline {
        text: text.to_owned(),
        style: TextStyle::default(),
        link: link.map(str::to_owned),
    };
    let mut paragraph = block(BlockKind::Paragraph, "");
    paragraph.content = vec![
        inline("see the ", None),
        inline("first  ", Some("#a")),
        inline("note", Some("#a")),
        inline(" and ", None),
        inline("web", Some("https://example.org/")),
    ];
    let mut item = block(BlockKind::ListItem { marker: None }, "");
    item.content = vec![inline("back", Some("#a"))];
    let mut code = block(BlockKind::Preformatted, "");
    code.content = vec![inline("src", Some("/c2.xhtml"))];
    let layout = Layout::new(
        &document(vec![paragraph, item, code]),
        &HashMap::new(),
        GEOMETRY,
    );
    let summary: Vec<(&str, &str)> = layout
        .links
        .iter()
        .map(|link| (link.href.as_str(), link.text.as_str()))
        .collect();
    assert_eq!(
        summary,
        [
            ("#a", "first note"),
            ("https://example.org/", "web"),
            ("#a", "back"),
            ("/c2.xhtml", "src"),
        ],
        "same target in another block: another link"
    );
    // "see the first note" / "and web": the link spans the line break.
    assert_eq!(
        page_texts(&layout, 0)[..2],
        ["see the first note", "and web"]
    );
    assert_eq!(layout.link_at(0, 3), None, "plain text");
    assert_eq!(layout.link_at(0, 8), Some(0));
    assert_eq!(layout.link_at(0, 13), Some(0), "the space inside the link");
    assert_eq!(layout.link_at(1, 4), Some(1));
    assert_eq!(layout.link_at(3, 2), Some(2), "after the list indent");
    assert_eq!(layout.link_at(3, 0), None);
    assert_eq!(layout.link_at(5, 0), Some(3));
    assert_eq!(layout.link_at(99, 0), None, "past the end");
}
