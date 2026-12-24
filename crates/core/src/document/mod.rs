//! Neutral model of a chapter for front-ends to lay out: blocks of styled
//! text, images, rules and simple tables (built from EPUB XHTML by
//! [`EpubRecord::read_chapter`](crate::EpubRecord::read_chapter), and from
//! book synopses by [`Document::from_synopsis`]).

use std::collections::HashMap;

use crate::{library::text::fold, xhtml};

mod highlight;

pub use highlight::BlockMatches;

/// Characters of context kept before a search match in snippets.
const SNIPPET_BEFORE: usize = 30;
/// Characters kept from the match start in snippets.
const SNIPPET_AFTER: usize = 70;

/// Inline text style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools)] // independent flags, as in HTML
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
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
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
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
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TableRow {
    /// Made of `<th>` cells.
    pub header: bool,
    /// Cell texts.
    pub cells: Vec<String>,
}

/// What a block is.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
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
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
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
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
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

    /// A book synopsis as blocks. HTML (as calibre and online databases
    /// store it) is parsed like a chapter; plain text becomes paragraphs at
    /// blank lines, its other line breaks kept. White space is trimmed from
    /// both ends of every block and empty blocks are dropped, so wrappers
    /// such as `<div><p>` or `<p>&nbsp;</p>` add no blank lines.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::Document;
    ///
    /// let html = Document::from_synopsis("<div><p> A <b>bold</b> tale.</p><p>&nbsp;</p></div>\n");
    /// assert_eq!(html.to_text(), "A bold tale.");
    /// assert!(html.blocks[0].content[1].style.bold);
    ///
    /// let plain = Document::from_synopsis("\n  First line.\nSecond line.\n\n\nNext.  \n");
    /// assert_eq!(plain.to_text(), "First line.\nSecond line.\n\nNext.");
    /// ```
    #[must_use]
    pub fn from_synopsis(synopsis: &str) -> Self {
        let synopsis = synopsis.trim();
        let mut document = if looks_like_html(synopsis) {
            let parsed = xhtml::parse(synopsis);
            if parsed.truncated {
                log::debug!("synopsis is not well-formed HTML, shown as plain text");
                plain_document(synopsis)
            } else {
                parsed
            }
        } else {
            plain_document(synopsis)
        };
        document.blocks.retain_mut(trim_block);
        document.anchors.clear();
        document
    }

    /// The document as plain text: blocks separated by blank lines (list
    /// items by line breaks), list markers and nesting kept, `> ` before
    /// quotes, tables one row per line. No trailing line break.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        let mut previous: Option<&BlockKind> = None;
        for block in &self.blocks {
            let body = block_text(block);
            if body.is_empty() {
                continue;
            }
            if let Some(previous) = previous {
                text.push('\n');
                if !(is_list_item(previous) && is_list_item(&block.kind)) {
                    text.push('\n');
                }
            }
            text.push_str(&body);
            previous = Some(&block.kind);
        }
        text
    }
}

/// The text has something like a tag: `<` followed by a letter, `/` or `!`,
/// and a `>` later on (`a < b` or `<3` are plain text).
fn looks_like_html(text: &str) -> bool {
    text.match_indices('<').any(|(index, _)| {
        let rest = &text[index + 1..];
        rest.starts_with(|character: char| {
            character.is_ascii_alphabetic() || character == '/' || character == '!'
        }) && rest.contains('>')
    })
}

/// Plain text → paragraphs split at blank lines; other line breaks are
/// forced breaks inside the paragraph.
fn plain_document(text: &str) -> Document {
    let mut blocks = Vec::new();
    let mut lines: Vec<&str> = Vec::new();
    for line in text.lines().chain(std::iter::once("")) {
        let line = line.trim_end();
        if !line.is_empty() {
            lines.push(line);
        } else if !lines.is_empty() {
            blocks.push(Block {
                kind: BlockKind::Paragraph,
                content: vec![Inline {
                    text: lines.join("\n"),
                    style: TextStyle::default(),
                    link: None,
                }],
                list_depth: 0,
                quote_depth: 0,
            });
            lines.clear();
        }
    }
    Document {
        blocks,
        ..Document::default()
    }
}

/// Trims white space (line breaks included) from both ends of a block of
/// running text; `false` when nothing is left.
fn trim_block(block: &mut Block) -> bool {
    if !matches!(
        block.kind,
        BlockKind::Paragraph | BlockKind::Heading(_) | BlockKind::ListItem { .. }
    ) {
        return true;
    }
    let content = &mut block.content;
    while let Some(first) = content.first_mut() {
        let trimmed = first.text.trim_start().to_owned();
        if trimmed.is_empty() {
            content.remove(0);
        } else {
            first.text = trimmed;
            break;
        }
    }
    while let Some(last) = content.last_mut() {
        let trimmed = last.text.trim_end().to_owned();
        if trimmed.is_empty() {
            content.pop();
        } else {
            last.text = trimmed;
            break;
        }
    }
    !content.is_empty()
}

fn is_list_item(kind: &BlockKind) -> bool {
    matches!(kind, BlockKind::ListItem { .. })
}

/// One block as text, every line indented for its quote and list nesting.
fn block_text(block: &Block) -> String {
    let prefix = format!(
        "{}{}",
        "> ".repeat(usize::from(block.quote_depth)),
        "  ".repeat(usize::from(block.list_depth.saturating_sub(1)))
    );
    let lead = match &block.kind {
        BlockKind::ListItem {
            marker: Some(marker),
        } => format!("{marker} "),
        BlockKind::ListItem { marker: None } => "  ".to_owned(),
        _ => String::new(),
    };
    let body = match &block.kind {
        BlockKind::Rule => "———".to_owned(),
        BlockKind::Table { rows } => rows
            .iter()
            .map(|row| row.cells.join(" | "))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => block.plain_text(),
    };
    if body.is_empty() {
        return body;
    }
    let continuation = format!("{prefix}{}", " ".repeat(lead.chars().count()));
    body.lines()
        .enumerate()
        .map(|(index, line)| {
            if index == 0 {
                format!("{prefix}{lead}{line}")
            } else {
                format!("{continuation}{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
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
    fn test_html_synopsis_is_parsed_and_trimmed() {
        let document = Document::from_synopsis(
            "\n <div>\n<p>\n  <br/>Paul <i>Atreides</i>.&nbsp;<br/><br/></p>\n<p>&nbsp;</p>\
             <ul><li>One</li><li><p>Two</p><p>more</p></li></ul>\
             <blockquote><p>Line<br>break</p></blockquote><hr/><p>End</p></div>",
        );
        assert_eq!(
            document.to_text(),
            "Paul Atreides.\n\n• One\n• Two\n  more\n\n> Line\n> break\n\n———\n\nEnd"
        );
        assert!(document.blocks[0].content[1].style.italic);
        assert!(document.anchors.is_empty());
    }

    #[test]
    fn test_plain_synopsis_keeps_its_lines() {
        let document = Document::from_synopsis("  One.\r\nTwo.  \n \n\n Three.\n");
        assert_eq!(document.blocks.len(), 2);
        assert_eq!(document.to_text(), "One.\nTwo.\n\nThree.");
        for plain in ["a < b, c > d", "a<b", "I <3 it", ""] {
            assert_eq!(Document::from_synopsis(plain).to_text(), plain);
        }
    }

    #[test]
    fn test_malformed_html_synopsis_falls_back_to_plain_text() {
        let synopsis = "<p>Before <!-- unclosed comment</p>";
        assert!(looks_like_html(synopsis));
        assert_eq!(Document::from_synopsis(synopsis).to_text(), synopsis);
    }

    #[test]
    fn test_to_text_of_tables_images_and_nested_lists() {
        let document = Document::from_synopsis(
            "<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>\
             <img src=\"x.png\" alt=\"Map\"/><img src=\"y.png\"/>\
             <ol start=\"3\"><li>Three<ul><li>Sub</li></ul></li></ol>",
        );
        assert_eq!(
            document.to_text(),
            "A | B\n1 | 2\n\nMap\n\n3. Three\n  ◦ Sub"
        );
    }

    #[test]
    fn test_anchor_lookup() {
        let mut document = Document::default();
        document.anchors.insert("note1".into(), 4);
        assert_eq!(document.anchor("note1"), Some(4));
        assert_eq!(document.anchor("missing"), None);
    }
}
