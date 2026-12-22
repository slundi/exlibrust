//! Synopsis of the detail pane: HTML or plain text ([`Document::from_synopsis`])
//! → styled lines, left to the pane to wrap.

use exlibrust_core::{Block, BlockKind, Document};
use ratatui::{
    style::Stylize,
    text::{Line, Span},
};

use crate::{reader::wrap::inline_style, theme::Themed};

/// Lines of a synopsis: blocks separated by blank lines (list items by
/// nothing), bold headings, list markers, `│ ` before quotes.
pub(crate) fn synopsis_lines(synopsis: &str) -> Vec<Line<'static>> {
    let document = Document::from_synopsis(synopsis);
    let mut lines = Vec::new();
    let mut previous_item: Option<bool> = None;
    for block in &document.blocks {
        let body = block_lines(block);
        if body.is_empty() {
            continue;
        }
        let item = matches!(block.kind, BlockKind::ListItem { .. });
        if previous_item.is_some_and(|previous| !(previous && item)) {
            lines.push(Line::default());
        }
        previous_item = Some(item);
        lines.extend(body);
    }
    lines
}

/// One block as lines, each starting with the block's indentation.
fn block_lines(block: &Block) -> Vec<Line<'static>> {
    let prefix = format!(
        "{}{}",
        "│ ".repeat(usize::from(block.quote_depth)),
        "  ".repeat(usize::from(block.list_depth.saturating_sub(1)))
    );
    let lead = match &block.kind {
        BlockKind::ListItem {
            marker: Some(marker),
        } => format!("{marker} "),
        BlockKind::ListItem { marker: None } => "  ".to_owned(),
        _ => String::new(),
    };
    let rows: Vec<Vec<Span<'static>>> = match &block.kind {
        BlockKind::Rule => vec![vec!["───".muted()]],
        BlockKind::Image { alt, .. } if alt.is_empty() => Vec::new(),
        BlockKind::Image { alt, .. } => vec![vec![format!("[{alt}]").muted()]],
        BlockKind::Table { rows } => rows
            .iter()
            .map(|row| {
                let text = row.cells.join(" │ ");
                vec![if row.header { text.bold() } else { text.into() }]
            })
            .collect(),
        BlockKind::Heading(_) => inline_rows(block)
            .into_iter()
            .map(|row| row.into_iter().map(Stylize::bold).collect())
            .collect(),
        _ => inline_rows(block),
    };
    let continuation = format!("{prefix}{}", " ".repeat(lead.chars().count()));
    rows.into_iter()
        .enumerate()
        .map(|(index, row)| {
            let indent = if index == 0 {
                format!("{prefix}{lead}")
            } else {
                continuation.clone()
            };
            let mut spans = Vec::with_capacity(row.len() + 1);
            if !indent.is_empty() {
                spans.push(Span::from(indent));
            }
            spans.extend(row);
            Line::from(spans)
        })
        .collect()
}

/// Styled spans of a block's text, split at forced line breaks.
fn inline_rows(block: &Block) -> Vec<Vec<Span<'static>>> {
    let mut rows = vec![Vec::new()];
    for inline in &block.content {
        let style = inline_style(inline.style, inline.link.is_some());
        for (index, part) in inline.text.split('\n').enumerate() {
            if index > 0 {
                rows.push(Vec::new());
            }
            if !part.is_empty()
                && let Some(row) = rows.last_mut()
            {
                row.push(Span::styled(part.to_owned(), style));
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use ratatui::style::Modifier;

    use super::*;

    fn texts(lines: &[Line<'_>]) -> Vec<String> {
        lines.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn test_html_synopsis_is_styled_and_trimmed() {
        let lines = synopsis_lines(
            "<div><p>\n<br/>A <b>bold</b> <a href=\"https://example.org\">link</a><br/>next</p>\
             <p>&nbsp;</p><h3>Part</h3><ul><li>One</li><li>Two</li></ul>\
             <blockquote><p>Quoted</p></blockquote><hr/><img src=\"a.png\" alt=\"Map\"/>\
             <img src=\"b.png\"/><table><tr><th>K</th><th>V</th></tr><tr><td>a</td><td>1</td></tr></table></div>",
        );
        assert_eq!(
            texts(&lines),
            [
                "A bold link",
                "next",
                "",
                "Part",
                "",
                "• One",
                "• Two",
                "",
                "│ Quoted",
                "",
                "───",
                "",
                "[Map]",
                "",
                "K │ V",
                "a │ 1",
            ]
        );
        let bold = &lines[0].spans[1];
        assert_eq!(bold.content, "bold");
        assert!(bold.style.add_modifier.contains(Modifier::BOLD));
        let link = &lines[0].spans[3];
        assert!(link.style.add_modifier.contains(Modifier::UNDERLINED));
        assert!(
            lines[3].spans[0]
                .style
                .add_modifier
                .contains(Modifier::BOLD)
        );
        assert!(
            lines[14].spans[0]
                .style
                .add_modifier
                .contains(Modifier::BOLD)
        );
        assert!(
            !lines[15].spans[0]
                .style
                .add_modifier
                .contains(Modifier::BOLD)
        );
    }

    #[test]
    fn test_plain_synopsis_and_nested_lists() {
        assert_eq!(
            texts(&synopsis_lines("\n\nOne.\nTwo.\n\n\nThree.\n\n")),
            ["One.", "Two.", "", "Three."]
        );
        assert_eq!(
            texts(&synopsis_lines(
                "<ol><li><p>First</p><p>more<br/>lines</p><ul><li>Sub</li></ul></li></ol>"
            )),
            ["1. First", "  more", "  lines", "  ◦ Sub"]
        );
        assert!(synopsis_lines("  \n<p> </p>").is_empty());
    }
}
