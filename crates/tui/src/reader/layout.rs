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

pub use super::wrap::LinkSpan;
use super::wrap::{Wrapped, preformatted_linked, table, width, wrap_linked};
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
    /// Cells that belong to links (numbers in [`Layout::links`]).
    pub links: Vec<LinkSpan>,
}

/// A link of the chapter: consecutive inlines of one block with the same
/// target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Target, as written in the chapter (see `exlibrust_core::resolve_link`).
    pub href: String,
    /// Text shown, spaces collapsed.
    pub text: String,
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
    /// Links, in reading order.
    pub links: Vec<Link>,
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
        let mut links = Vec::new();
        let blocks = &document.blocks;
        for (index, block) in blocks.iter().enumerate() {
            let numbers = collect_links(block, &mut links);
            let rows = block_rows(block, &numbers, image_sizes, geometry);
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
            links,
        }
    }

    /// Number of pages.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Link under column `column` of row `row`, if any.
    pub fn link_at(&self, row: usize, column: u16) -> Option<usize> {
        self.rows
            .get(row)?
            .links
            .iter()
            .find(|span| span.columns.contains(&column))
            .map(|span| span.link)
    }

    /// Rows of page `page` (empty past the end).
    #[cfg(test)]
    pub fn page_rows(&self, page: usize) -> &[Row] {
        let Some(&start) = self.pages.get(page) else {
            return &[];
        };
        let end = self.pages.get(page + 1).copied().unwrap_or(self.rows.len());
        &self.rows[start..end]
    }

    /// Page showing the start of `block` (the last page if it is past the
    /// end).
    #[cfg(test)]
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
    #[cfg(test)]
    pub fn first_block(&self, page: usize) -> usize {
        self.page_rows(page).first().map_or(0, |row| row.block)
    }

    /// Page holding row `row` (the last page past the end).
    pub fn page_of_row(&self, row: usize) -> usize {
        self.pages
            .partition_point(|&start| start <= row)
            .saturating_sub(1)
    }

    /// First row of `page` (0 past the end).
    pub fn page_start(&self, page: usize) -> usize {
        self.pages.get(page).copied().unwrap_or(0)
    }

    /// First row of `block` (the last row if it is past the end).
    pub fn row_of_block(&self, block: usize) -> usize {
        self.rows
            .iter()
            .position(|row| row.block >= block)
            .unwrap_or(self.rows.len().saturating_sub(1))
    }

    /// `true` if a page starts at row `row`.
    pub fn starts_page(&self, row: usize) -> bool {
        self.pages.binary_search(&row).is_ok()
    }

    /// Block of row `row` (0 when there is none).
    pub fn block_of_row(&self, row: usize) -> usize {
        self.rows.get(row).map_or(0, |row| row.block)
    }
}

/// Whether `next` follows `block` without a blank row (items of a list).
fn joined(block: &Block, next: &Block) -> bool {
    matches!(block.kind, BlockKind::ListItem { .. })
        && matches!(next.kind, BlockKind::ListItem { .. })
}

/// Adds the links of `block` to `links`; returns the link number of each of
/// its inlines.
fn collect_links(block: &Block, links: &mut Vec<Link>) -> Vec<Option<usize>> {
    let first = links.len();
    let mut previous: Option<&str> = None;
    let mut numbers = Vec::with_capacity(block.content.len());
    for inline in &block.content {
        let Some(href) = inline.link.as_deref() else {
            previous = None;
            numbers.push(None);
            continue;
        };
        if previous != Some(href) {
            links.push(Link {
                href: href.to_owned(),
                text: String::new(),
            });
        }
        previous = Some(href);
        let number = links.len() - 1;
        links[number].text.push_str(&inline.text);
        numbers.push(Some(number));
    }
    for link in &mut links[first..] {
        link.text = link.text.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    numbers
}

/// A row's content and link cells, not yet paginated.
type Pending = (RowContent, Vec<LinkSpan>);

/// Rows of one block, not yet paginated; `links`: link number of each
/// inline.
fn block_rows(
    block: &Block,
    links: &[Option<usize>],
    image_sizes: &HashMap<String, (u32, u32)>,
    geometry: Geometry,
) -> Vec<Pending> {
    let column = usize::from(geometry.width);
    let quote: Vec<Span<'static>> = (0..block.quote_depth).map(|_| "│ ".muted()).collect();
    let text = |lines: Vec<Wrapped>| {
        lines
            .into_iter()
            .map(|wrapped| (RowContent::Text(wrapped.line), wrapped.links))
            .collect()
    };
    let plain = |lines: Vec<Line<'static>>| {
        lines
            .into_iter()
            .map(|line| (RowContent::Text(line), Vec::new()))
            .collect()
    };
    let content = &block.content;
    match &block.kind {
        BlockKind::Heading(level) => {
            let style = match level {
                1 | 2 => theme().accent.add_modifier(Modifier::BOLD),
                _ => Style::new().bold(),
            };
            text(wrap_linked(content, links, style, column, (&quote, &quote)))
        }
        BlockKind::Paragraph => {
            let style = if block.quote_depth > 0 {
                Style::new().italic()
            } else {
                Style::new()
            };
            text(wrap_linked(content, links, style, column, (&quote, &quote)))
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
            text(wrap_linked(
                content,
                links,
                Style::new(),
                column,
                (&first, &rest),
            ))
        }
        BlockKind::Preformatted => text(preformatted_linked(
            content,
            links,
            Style::new().magenta(),
            column,
            &quote,
        )),
        BlockKind::Rule => {
            let rule = "─".repeat(RULE_WIDTH.min(column));
            let padding = " ".repeat(column.saturating_sub(RULE_WIDTH) / 2);
            plain(vec![Line::from(vec![Span::raw(padding), rule.muted()])])
        }
        BlockKind::Table { rows } => plain(table(rows, column, &quote)),
        BlockKind::Image { href, alt } => match image_sizes.get(href) {
            Some(&pixels) => {
                let size = image_cells(pixels, geometry);
                let mut rows = vec![(
                    RowContent::Image {
                        href: href.clone(),
                        size,
                    },
                    Vec::new(),
                )];
                rows.extend((1..size.1).map(|_| (RowContent::Covered, Vec::new())));
                rows
            }
            None => {
                let label = if alt.trim().is_empty() {
                    "[image]".to_owned()
                } else {
                    format!("[image: {}]", alt.trim())
                };
                plain(vec![Line::from(label.muted().italic())])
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
            links: Vec::new(),
        });
        self.used += 1;
    }

    fn place(&mut self, block: usize, contents: Vec<Pending>, keep_with_next: bool) {
        if keep_with_next && self.used + contents.len() + 1 > self.height {
            self.new_page();
        }
        let mut contents = contents.into_iter();
        while let Some((content, links)) = contents.next() {
            let needed = match &content {
                RowContent::Image { size, .. } => usize::from(size.1),
                _ => 1,
            };
            if self.used + needed > self.height {
                self.new_page();
            }
            let covered = needed - 1;
            self.rows.push(Row {
                block,
                content,
                links,
            });
            for _ in 0..covered {
                if let Some((content, links)) = contents.next() {
                    self.rows.push(Row {
                        block,
                        content,
                        links,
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
