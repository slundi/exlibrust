//! Where a search matches inside a document, for front-ends that highlight
//! the matched text (the same folding as [`Document::find`]: case, accents
//! and ligatures ignored).

use std::ops::Range;

use super::{Document, fold_text};

/// The matches of a query in one block.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockMatches {
    /// Index of the block.
    pub block: usize,
    /// Matches as character ranges (Unicode scalar values, not bytes) of the
    /// block's [`plain_text`](super::Block::plain_text), in order, never
    /// overlapping.
    pub ranges: Vec<Range<usize>>,
}

impl Document {
    /// Every match of `query` in every block, as character ranges of the
    /// block's plain text (for inline text blocks, the concatenation of their
    /// inlines). A blank query matches nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::{Block, BlockKind, Document, Inline, TextStyle};
    ///
    /// let inline = |text: &str| Inline { text: text.into(), style: TextStyle::default(), link: None };
    /// let block = Block {
    ///     kind: BlockKind::Paragraph,
    ///     content: vec![inline("Café "), inline("or cafe")],
    ///     list_depth: 0,
    ///     quote_depth: 0,
    /// };
    /// let document = Document { blocks: vec![block], ..Document::default() };
    /// let matches = document.match_ranges("CAFE");
    /// assert_eq!(matches[0].ranges, vec![0..4, 8..12]);
    /// ```
    #[must_use]
    pub fn match_ranges(&self, query: &str) -> Vec<BlockMatches> {
        let (needle, _) = fold_text(query.trim());
        if needle.is_empty() {
            return Vec::new();
        }
        self.blocks
            .iter()
            .enumerate()
            .filter_map(|(index, block)| {
                let (haystack, origins) = fold_text(&block.plain_text());
                let mut ranges: Vec<Range<usize>> = Vec::new();
                let mut from = 0;
                while let Some(found) = haystack[from..].find(&needle) {
                    let start = from + found;
                    let end = start + needle.len();
                    let range = origins[start]..origins[end - 1] + 1;
                    // A folded character may expand to several (œ → oe): a
                    // match starting inside the previous one's last
                    // character is dropped, so ranges never overlap.
                    if ranges.last().is_none_or(|last| last.end <= range.start) {
                        ranges.push(range);
                    }
                    from = end;
                }
                (!ranges.is_empty()).then_some(BlockMatches {
                    block: index,
                    ranges,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::{Block, BlockKind, Document, Inline, TextStyle};

    fn document(texts: &[&str]) -> Document {
        Document {
            blocks: texts
                .iter()
                .map(|text| Block {
                    kind: BlockKind::Paragraph,
                    content: vec![Inline {
                        text: (*text).into(),
                        style: TextStyle::default(),
                        link: None,
                    }],
                    list_depth: 0,
                    quote_depth: 0,
                })
                .collect(),
            ..Document::default()
        }
    }

    #[test]
    fn test_match_ranges_finds_every_match_in_characters() {
        let found = document(&["No match", "Ünïcode: über ÜBER", "über"]).match_ranges("uber");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].block, 1);
        assert_eq!(found[0].ranges, vec![9..13, 14..18]);
        assert_eq!(found[1].block, 2);
        assert_eq!(found[1].ranges, vec![0..4]);
    }

    #[test]
    fn test_match_ranges_maps_folded_ligatures_back() {
        let found = document(&["Un cœur, un coeur"]).match_ranges("coeur");
        assert_eq!(found[0].ranges, vec![3..7, 12..17]);
    }

    #[test]
    fn test_match_ranges_of_a_blank_query_is_empty() {
        assert!(document(&["text"]).match_ranges("  ").is_empty());
    }

    #[test]
    fn test_match_ranges_never_overlap() {
        assert_eq!(
            document(&["aaaa"]).match_ranges("aa")[0].ranges,
            vec![0..2, 2..4]
        );
        let found = document(&["œe"]).match_ranges("e");
        assert_eq!(found[0].ranges, vec![0..1, 1..2]);
    }
}
