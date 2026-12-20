//! Chapter layout: [`Document`] blocks → terminal rows → pages.
//!
//! Pages never split an image, a heading is kept with the line after it,
//! and pages do not start with a blank row. Positions are kept as block
//! indexes so a re-flow (resize, width change) lands on the same text.

use std::collections::HashMap;

use exlibrust_core::{Block, BlockKind, Document};
use ratatui::{
    style::{Modifier, Style, Stylize},
    text::{Line, Span},
};

use super::wrap::{preformatted, table, width, wrap};
use crate::theme::{Themed, theme};

/// Longest horizontal rule, in cells.
const RULE_WIDTH: usize = 24;

/// Geometry of the text column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    /// Column width in cells.
    pub width: u16,
    /// Rows per page.
    pub height: u16,
    /// Cell size in pixels (width, height), to size images.
    pub font: (u16, u16),
}

/// What a row shows.
#[derive(Debug, Clone, PartialEq)]
pub enum RowContent {
    /// A line of text.
    Text(Line<'static>),
    /// Top row of an image of `size` cells; the rows below are `Covered`.
    Image {
        /// Root-relative location in the book.
        href: String,
        /// Columns and rows.
        size: (u16, u16),
    },
    /// Under an image.
    Covered,
    /// Space between blocks.
    Blank,
}

/// One terminal row.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Index of the block it belongs to.
    pub block: usize,
    /// Content.
    pub content: RowContent,
}

/// A chapter laid out for one geometry.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// Geometry it was computed for.
    pub geometry: Geometry,
    /// All rows.
    pub rows: Vec<Row>,
    /// First row of each page (never empty).
    pub pages: Vec<usize>,
}

impl Layout {
    /// Lays out `document`; `image_sizes` gives image pixel sizes by href
    /// (images without one are shown as their alternative text).
    pub fn new(
        document: &Document,
        image_sizes: &HashMap<String, (u32, u32)>,
        geometry: Geometry,
    ) -> Self {
        let mut paginator = Paginator::new(geometry.height);
        let blocks = &document.blocks;
        for (index, block) in blocks.iter().enumerate() {
            let rows = block_rows(block, image_sizes, geometry);
            let keep_with_next = matches!(block.kind, BlockKind::Heading(_));
            paginator.place(index, rows, keep_with_next);
            let next = blocks.get(index + 1);
            if next.is_some_and(|next| !joined(block, next)) {
                paginator.blank(index);
            }
        }
        let (rows, pages) = paginator.finish();
        Self {
            geometry,
            rows,
            pages,
        }
    }

    /// Number of pages.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Rows of page `page` (empty past the end).
    pub fn page_rows(&self, page: usize) -> &[Row] {
        let Some(&start) = self.pages.get(page) else {
            return &[];
        };
        let end = self.pages.get(page + 1).copied().unwrap_or(self.rows.len());
        &self.rows[start..end]
    }

    /// Page showing the start of `block` (the last page if it is past the
    /// end).
    pub fn page_of_block(&self, block: usize) -> usize {
        let row = self
            .rows
            .iter()
            .position(|row| row.block >= block)
            .unwrap_or(self.rows.len().saturating_sub(1));
        self.pages
            .iter()
            .rposition(|&start| start <= row)
            .unwrap_or(0)
    }

    /// Block of the first row of `page`.
    pub fn first_block(&self, page: usize) -> usize {
        self.page_rows(page).first().map_or(0, |row| row.block)
    }
}

/// Whether `next` follows `block` without a blank row (items of a list).
fn joined(block: &Block, next: &Block) -> bool {
    matches!(block.kind, BlockKind::ListItem { .. })
        && matches!(next.kind, BlockKind::ListItem { .. })
}

/// Rows of one block, not yet paginated.
fn block_rows(
    block: &Block,
    image_sizes: &HashMap<String, (u32, u32)>,
    geometry: Geometry,
) -> Vec<RowContent> {
    let column = usize::from(geometry.width);
    let quote: Vec<Span<'static>> = (0..block.quote_depth).map(|_| "│ ".muted()).collect();
    let text = |lines: Vec<Line<'static>>| lines.into_iter().map(RowContent::Text).collect();
    match &block.kind {
        BlockKind::Heading(level) => {
            let style = match level {
                1 | 2 => theme().accent.add_modifier(Modifier::BOLD),
                _ => Style::new().bold(),
            };
            text(wrap(&block.content, style, column, &quote, &quote))
        }
        BlockKind::Paragraph => {
            let style = if block.quote_depth > 0 {
                Style::new().italic()
            } else {
                Style::new()
            };
            text(wrap(&block.content, style, column, &quote, &quote))
        }
        BlockKind::ListItem { marker } => {
            let indent = " ".repeat(2 * usize::from(block.list_depth.saturating_sub(1)));
            let marker_text = marker.as_deref().unwrap_or("•");
            let hanging = " ".repeat(width(marker_text) + 1);
            let mut first = quote.clone();
            first.push(Span::raw(indent.clone()));
            match marker {
                Some(marker) => first.push(format!("{marker} ").muted()),
                None => first.push(Span::raw(hanging.clone())),
            }
            let mut rest = quote;
            rest.push(Span::raw(indent + &hanging));
            text(wrap(&block.content, Style::new(), column, &first, &rest))
        }
        BlockKind::Preformatted => text(preformatted(
            &block.content,
            Style::new().magenta(),
            column,
            &quote,
        )),
        BlockKind::Rule => {
            let rule = "─".repeat(RULE_WIDTH.min(column));
            let padding = " ".repeat(column.saturating_sub(RULE_WIDTH) / 2);
            vec![RowContent::Text(Line::from(vec![
                Span::raw(padding),
                rule.muted(),
            ]))]
        }
        BlockKind::Table { rows } => text(table(rows, column, &quote)),
        BlockKind::Image { href, alt } => match image_sizes.get(href) {
            Some(&pixels) => {
                let size = image_cells(pixels, geometry);
                let mut rows = vec![RowContent::Image {
                    href: href.clone(),
                    size,
                }];
                rows.extend((1..size.1).map(|_| RowContent::Covered));
                rows
            }
            None => {
                let label = if alt.trim().is_empty() {
                    "[image]".to_owned()
                } else {
                    format!("[image: {}]", alt.trim())
                };
                vec![RowContent::Text(Line::from(label.muted().italic()))]
            }
        },
    }
}

/// Cells taken by an image shown at its natural size, shrunk to fit the
/// column and one page.
fn image_cells(pixels: (u32, u32), geometry: Geometry) -> (u16, u16) {
    let font_width = f64::from(geometry.font.0.max(1));
    let font_height = f64::from(geometry.font.1.max(1));
    let image_width = f64::from(pixels.0.max(1));
    let image_height = f64::from(pixels.1.max(1));
    let scale = 1f64
        .min(f64::from(geometry.width) * font_width / image_width)
        .min(f64::from(geometry.height) * font_height / image_height);
    let cells = |pixels: f64, font: f64, limit: u16| -> u16 {
        let count = (pixels * scale / font).ceil().max(1.0);
        // Bounded by `limit`, so the conversion cannot truncate.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let count = count.min(f64::from(limit.max(1))) as u16;
        count
    };
    (
        cells(image_width, font_width, geometry.width),
        cells(image_height, font_height, geometry.height),
    )
}

/// Cuts rows into pages.
struct Paginator {
    height: usize,
    rows: Vec<Row>,
    pages: Vec<usize>,
    /// Rows used on the current page.
    used: usize,
}

impl Paginator {
    fn new(height: u16) -> Self {
        Self {
            height: usize::from(height.max(1)),
            rows: Vec::new(),
            pages: vec![0],
            used: 0,
        }
    }

    fn new_page(&mut self) {
        if self.used > 0 {
            self.pages.push(self.rows.len());
            self.used = 0;
        }
    }

    fn blank(&mut self, block: usize) {
        if self.used == 0 {
            return;
        }
        if self.used >= self.height {
            self.new_page();
            return;
        }
        self.rows.push(Row {
            block,
            content: RowContent::Blank,
        });
        self.used += 1;
    }

    fn place(&mut self, block: usize, contents: Vec<RowContent>, keep_with_next: bool) {
        if keep_with_next && self.used + contents.len() + 1 > self.height {
            self.new_page();
        }
        let mut contents = contents.into_iter().peekable();
        while let Some(content) = contents.next() {
            let needed = match &content {
                RowContent::Image { size, .. } => usize::from(size.1),
                _ => 1,
            };
            if self.used + needed > self.height {
                self.new_page();
            }
            let covered = needed - 1;
            self.rows.push(Row { block, content });
            for _ in 0..covered {
                if let Some(row) = contents.next() {
                    self.rows.push(Row {
                        block,
                        content: row,
                    });
                }
            }
            self.used += needed;
        }
    }

    fn finish(mut self) -> (Vec<Row>, Vec<usize>) {
        // A trailing page break leaves an empty last page.
        if self.pages.len() > 1 && self.pages.last() == Some(&self.rows.len()) {
            self.pages.pop();
        }
        (self.rows, self.pages)
    }
}

#[cfg(test)]
mod tests {
    use exlibrust_core::{Inline, TextStyle};

    use super::*;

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
    fn test_empty_document_has_one_empty_page() {
        let layout = Layout::new(&Document::default(), &HashMap::new(), GEOMETRY);
        assert_eq!(layout.page_count(), 1);
        assert!(layout.page_rows(0).is_empty());
        assert_eq!(layout.first_block(0), 0);
        assert_eq!(layout.page_of_block(3), 0);
    }
}
