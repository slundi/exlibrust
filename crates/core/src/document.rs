//! Neutral model of a chapter for front-ends to lay out: blocks of styled
//! text, images, rules and simple tables (built from EPUB XHTML by
//! [`EpubRecord::read_chapter`](crate::EpubRecord::read_chapter)).

use std::collections::HashMap;

use crate::library::text::fold;

/// Characters of context kept before a search match in snippets.
const SNIPPET_BEFORE: usize = 30;
/// Characters kept from the match start in snippets.
const SNIPPET_AFTER: usize = 70;

/// Inline text style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools)] // independent flags, as in HTML
pub struct TextStyle {
    /// `<b>`, `<strong>`.
    pub bold: bool,
    /// `<i>`, `<em>`, `<cite>`.
    pub italic: bool,
    /// `<code>`, `<kbd>`, `<samp>`.
    pub code: bool,
    /// `<s>`, `<del>`.
    pub strike: bool,
    /// `<u>`, `<ins>`.
    pub underline: bool,
    /// `<sup>`.
    pub superscript: bool,
    /// `<sub>`.
    pub subscript: bool,
}

/// A run of text with one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inline {
    /// Text; whitespace already collapsed outside preformatted blocks. A
    /// `"\n"` is a forced line break (`<br>`).
    pub text: String,
    /// Style.
    pub style: TextStyle,
    /// Link target (root-relative inside the book, or an external URL).
    pub link: Option<String>,
}

/// One row of a [`BlockKind::Table`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableRow {
    /// Made of `<th>` cells.
    pub header: bool,
    /// Cell texts.
    pub cells: Vec<String>,
}

/// What a block is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind {
    /// `<h1>`–`<h6>`, level 1–6.
    Heading(u8),
    /// Paragraph or any other block of running text.
    Paragraph,
    /// Paragraph inside a list item; `marker` (`•`, `3.`) is set on the
    /// item's first block only.
    ListItem {
        /// Bullet or number of the item.
        marker: Option<String>,
    },
    /// `<pre>`: whitespace and line breaks kept.
    Preformatted,
    /// Image (`<img>`, SVG `<image>`).
    Image {
        /// Root-relative location inside the book.
        href: String,
        /// Alternative text.
        alt: String,
    },
    /// `<hr>`.
    Rule,
    /// `<table>`, cells reduced to plain text.
    Table {
        /// Rows in order.
        rows: Vec<TableRow>,
    },
}

/// One block of a [`Document`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// What the block is.
    pub kind: BlockKind,
    /// Text content (empty for images, rules and tables).
    pub content: Vec<Inline>,
    /// Nesting of lists (0 outside lists).
    pub list_depth: u8,
    /// Nesting of block quotes.
    pub quote_depth: u8,
}

impl Block {
    /// Plain text: inline texts, table cells joined by spaces, image
    /// alternative text.
    #[must_use]
    pub fn plain_text(&self) -> String {
        match &self.kind {
            BlockKind::Image { alt, .. } => alt.clone(),
            BlockKind::Table { rows } => rows
                .iter()
                .flat_map(|row| row.cells.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" "),
            _ => self
                .content
                .iter()
                .map(|inline| inline.text.as_str())
                .collect(),
        }
    }
}

/// A search match inside a [`Document`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentMatch {
    /// Index of the matching block.
    pub block: usize,
    /// Text around the first match in the block.
    pub snippet: String,
}

/// A chapter as blocks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Document {
    /// Blocks in reading order.
    pub blocks: Vec<Block>,
    /// Element `id`s → index of the block where they appear (link and table
    /// of contents targets).
    pub anchors: HashMap<String, usize>,
    /// The XHTML was malformed: the end of the chapter could not be read.
    pub truncated: bool,
}

impl Document {
    /// Block where the element with this `id` appears.
    #[must_use]
    pub fn anchor(&self, id: &str) -> Option<usize> {
        self.anchors.get(id).copied()
    }

    /// Blocks containing `query`, ignoring case and Latin accents, with a
    /// snippet around the first match of each. A blank query matches nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::{Block, BlockKind, Document, Inline, TextStyle};
    ///
    /// let block = Block {
    ///     kind: BlockKind::Paragraph,
    ///     content: vec![Inline { text: "Café de Flore".into(), style: TextStyle::default(), link: None }],
    ///     list_depth: 0,
    ///     quote_depth: 0,
    /// };
    /// let document = Document { blocks: vec![block], ..Document::default() };
    /// assert_eq!(document.find("CAFE")[0].block, 0);
    /// ```
    #[must_use]
    pub fn find(&self, query: &str) -> Vec<DocumentMatch> {
        let (needle, _) = fold_text(query.trim());
        if needle.is_empty() {
            return Vec::new();
        }
        self.blocks
            .iter()
            .enumerate()
            .filter_map(|(index, block)| {
                let text = block.plain_text();
                let (haystack, origins) = fold_text(&text);
                let start = haystack.find(&needle)?;
                Some(DocumentMatch {
                    block: index,
                    snippet: snippet(&text, origins[start]),
                })
            })
            .collect()
    }
}

/// Lowercase, accent-folded copy of `text`, and for each byte of the copy
/// the index of the character of `text` it comes from.
fn fold_text(text: &str) -> (String, Vec<usize>) {
    let mut folded = String::with_capacity(text.len());
    let mut origins = Vec::with_capacity(text.len());
    for (index, character) in text.chars().enumerate() {
        for lower in character.to_lowercase() {
            let start = folded.len();
            match fold(lower) {
                Some(replacement) => folded.push_str(replacement),
                None => folded.push(lower),
            }
            origins.resize(origins.len() + folded.len() - start, index);
        }
    }
    (folded, origins)
}

/// Up to [`SNIPPET_BEFORE`] characters before `start` and
/// [`SNIPPET_AFTER`] from it, on one line, with `…` where cut.
fn snippet(text: &str, start: usize) -> String {
    let characters: Vec<char> = text
        .chars()
        .map(|character| {
            if character.is_whitespace() {
                ' '
            } else {
                character
            }
        })
        .collect();
    let from = start.saturating_sub(SNIPPET_BEFORE);
    let to = (start + SNIPPET_AFTER).min(characters.len());
    let mut snippet: String = characters[from..to].iter().collect();
    if from > 0 {
        snippet.insert(0, '…');
    }
    if to < characters.len() {
        snippet.push('…');
    }
    snippet
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paragraph(text: &str) -> Block {
        Block {
            kind: BlockKind::Paragraph,
            content: vec![Inline {
                text: text.into(),
                style: TextStyle::default(),
                link: None,
            }],
            list_depth: 0,
            quote_depth: 0,
        }
    }

    #[test]
    fn test_plain_text_of_each_kind() {
        assert_eq!(paragraph("abc").plain_text(), "abc");
        let image = Block {
            kind: BlockKind::Image {
                href: "/a.png".into(),
                alt: "A map".into(),
            },
            ..paragraph("")
        };
        assert_eq!(image.plain_text(), "A map");
        let table = Block {
            kind: BlockKind::Table {
                rows: vec![TableRow {
                    header: true,
                    cells: vec!["a".into(), "b".into()],
                }],
            },
            ..paragraph("")
        };
        assert_eq!(table.plain_text(), "a b");
    }

    #[test]
    fn test_find_ignores_case_and_accents() {
        let document = Document {
            blocks: vec![
                paragraph("Nothing here."),
                paragraph("Une ÉTÉ à Paris, cœur de la ville."),
            ],
            ..Document::default()
        };
        let matches = document.find("ete a paris");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].block, 1);
        assert!(matches[0].snippet.contains("ÉTÉ à Paris"));
        assert_eq!(document.find("coeur")[0].block, 1, "ligature folded");
        assert!(document.find("  ").is_empty());
        assert!(document.find("absent").is_empty());
    }

    #[test]
    fn test_snippet_is_cut_around_the_match() {
        let text = format!("{}needle{}", "a".repeat(50), "b\n".repeat(60));
        let document = Document {
            blocks: vec![paragraph(&text)],
            ..Document::default()
        };
        let snippet = &document.find("NEEDLE")[0].snippet;
        assert!(
            snippet.starts_with('…') && snippet.ends_with('…'),
            "{snippet}"
        );
        assert!(
            snippet.contains("aaaneedleb b"),
            "newlines flattened: {snippet}"
        );
        assert_eq!(snippet.chars().count(), SNIPPET_BEFORE + SNIPPET_AFTER + 2);
    }

    #[test]
    fn test_fold_text_maps_back_to_source_characters() {
        let (folded, origins) = fold_text("Œuf É");
        assert_eq!(folded, "oeuf e");
        assert_eq!(origins, [0, 0, 1, 2, 3, 4]);
    }

    #[test]
    fn test_anchor_lookup() {
        let mut document = Document::default();
        document.anchors.insert("note1".into(), 4);
        assert_eq!(document.anchor("note1"), Some(4));
        assert_eq!(document.anchor("missing"), None);
    }
}
