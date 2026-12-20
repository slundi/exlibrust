//! Word wrapping of styled inline text and plain-text tables into terminal
//! lines (widths measured in cells, so wide characters count double).

use exlibrust_core::{Inline, TableRow, TextStyle};
use ratatui::{
    style::{Style, Stylize},
    text::{Line, Span},
};

/// Narrowest table column before tables fall back to one line per row.
const MIN_COLUMN: usize = 3;
/// Cell separator in tables.
const SEPARATOR: &str = " │ ";

/// Terminal style of an inline style.
pub fn inline_style(style: TextStyle, link: bool) -> Style {
    let mut result = Style::new();
    if style.bold {
        result = result.bold();
    }
    if style.italic {
        result = result.italic();
    }
    if style.underline || link {
        result = result.underlined();
    }
    if style.strike {
        result = result.crossed_out();
    }
    if style.code {
        result = result.magenta();
    }
    if style.superscript || style.subscript {
        result = result.dim();
    }
    result
}

/// Display width of a string in cells.
pub fn width(text: &str) -> usize {
    Span::raw(text).width()
}

/// A word: consecutive non-space characters, possibly in several styles.
#[derive(Debug, Default)]
struct Word {
    parts: Vec<(String, Style)>,
    width: usize,
    space_before: bool,
}

impl Word {
    fn push(&mut self, character: char, style: Style) {
        // No-break spaces keep words together but are drawn as spaces.
        let character = if character == '\u{a0}' {
            ' '
        } else {
            character
        };
        let mut buffer = [0; 4];
        self.width += width(character.encode_utf8(&mut buffer));
        match self.parts.last_mut() {
            Some((text, last)) if *last == style => text.push(character),
            _ => self.parts.push((character.to_string(), style)),
        }
    }
}

enum Token {
    Word(Word),
    Break,
}

fn tokens(inlines: &[Inline], base: Style) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut word = Word::default();
    let mut space = false;
    let finish = |word: &mut Word, tokens: &mut Vec<Token>| {
        if !word.parts.is_empty() {
            tokens.push(Token::Word(std::mem::take(word)));
        }
    };
    for inline in inlines {
        let style = base.patch(inline_style(inline.style, inline.link.is_some()));
        for character in inline.text.chars() {
            match character {
                '\n' => {
                    finish(&mut word, &mut tokens);
                    tokens.push(Token::Break);
                    space = false;
                }
                ' ' | '\t' | '\r' => {
                    finish(&mut word, &mut tokens);
                    space = true;
                }
                other => {
                    if word.parts.is_empty() {
                        word.space_before = space;
                        space = false;
                    }
                    word.push(other, style);
                }
            }
        }
    }
    finish(&mut word, &mut tokens);
    tokens
}

/// Wraps running text to `width` cells. Every line starts with `first`
/// (first line) or `rest` (following lines), whose widths are subtracted.
pub fn wrap(
    inlines: &[Inline],
    base: Style,
    width_limit: usize,
    first: &[Span<'static>],
    rest: &[Span<'static>],
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut builder = LineBuilder::new(first, width_limit);
    for token in tokens(inlines, base) {
        match token {
            Token::Break => {
                lines.push(builder.finish());
                builder = LineBuilder::new(rest, width_limit);
            }
            Token::Word(word) => {
                let needed = word.width + usize::from(!builder.is_empty() && word.space_before);
                if !builder.is_empty() && builder.used + needed > builder.available {
                    lines.push(builder.finish());
                    builder = LineBuilder::new(rest, width_limit);
                }
                if word.width > builder.available {
                    // Longer than a line: cut it.
                    for (text, style) in word.parts {
                        for character in text.chars() {
                            let mut buffer = [0; 4];
                            let character_width = width(character.encode_utf8(&mut buffer));
                            if builder.used + character_width > builder.available
                                && !builder.is_empty()
                            {
                                lines.push(builder.finish());
                                builder = LineBuilder::new(rest, width_limit);
                            }
                            builder.push(character.to_string(), style, character_width);
                        }
                    }
                } else {
                    if !builder.is_empty() && word.space_before {
                        builder.push(" ".to_owned(), base, 1);
                    }
                    for (text, style) in word.parts {
                        let text_width = width(&text);
                        builder.push(text, style, text_width);
                    }
                }
            }
        }
    }
    if !builder.is_empty() || lines.is_empty() {
        lines.push(builder.finish());
    }
    lines
}

/// Preformatted text: line breaks and spaces kept, long lines cut.
pub fn preformatted(
    inlines: &[Inline],
    base: Style,
    width_limit: usize,
    prefix: &[Span<'static>],
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut builder = LineBuilder::new(prefix, width_limit);
    for inline in inlines {
        let style = base.patch(inline_style(inline.style, inline.link.is_some()));
        for character in inline.text.chars() {
            if character == '\n' {
                lines.push(builder.finish());
                builder = LineBuilder::new(prefix, width_limit);
                continue;
            }
            let character = if character == '\t' { ' ' } else { character };
            let mut buffer = [0; 4];
            let character_width = width(character.encode_utf8(&mut buffer));
            if builder.used + character_width > builder.available && !builder.is_empty() {
                lines.push(builder.finish());
                builder = LineBuilder::new(prefix, width_limit);
            }
            builder.push(character.to_string(), style, character_width);
        }
    }
    lines.push(builder.finish());
    lines
}

/// A table with columns sized to fit `width_limit`; one wrapped line per
/// row when the columns cannot fit.
pub fn table(
    rows: &[TableRow],
    width_limit: usize,
    prefix: &[Span<'static>],
) -> Vec<Line<'static>> {
    let available = width_limit.saturating_sub(spans_width(prefix));
    let columns = rows.iter().map(|row| row.cells.len()).max().unwrap_or(0);
    let separators = width(SEPARATOR) * columns.saturating_sub(1);
    if columns == 0 || available < separators + MIN_COLUMN * columns {
        return rows
            .iter()
            .flat_map(|row| {
                let inline = Inline {
                    text: row.cells.join(" · "),
                    style: TextStyle {
                        bold: row.header,
                        ..TextStyle::default()
                    },
                    link: None,
                };
                wrap(&[inline], Style::new(), width_limit, prefix, prefix)
            })
            .collect();
    }
    let mut widths = vec![0; columns];
    for row in rows {
        for (column, cell) in row.cells.iter().enumerate() {
            widths[column] = widths[column].max(width(cell)).max(1);
        }
    }
    // Shrink the widest column until everything fits.
    while widths.iter().sum::<usize>() + separators > available {
        let Some(widest) = widths
            .iter_mut()
            .filter(|column| **column > MIN_COLUMN)
            .max_by_key(|column| **column)
        else {
            break;
        };
        *widest -= 1;
    }

    let mut lines = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let style = if row.header {
            Style::new().bold()
        } else {
            Style::new()
        };
        let cells: Vec<Vec<Line<'static>>> = widths
            .iter()
            .enumerate()
            .map(|(column, column_width)| {
                let text = row.cells.get(column).cloned().unwrap_or_default();
                let inline = Inline {
                    text,
                    style: TextStyle::default(),
                    link: None,
                };
                wrap(&[inline], style, *column_width, &[], &[])
            })
            .collect();
        let height = cells.iter().map(Vec::len).max().unwrap_or(1);
        for line_index in 0..height {
            let mut spans = prefix.to_vec();
            for (column, (cell, column_width)) in cells.iter().zip(&widths).enumerate() {
                if column > 0 {
                    spans.push(SEPARATOR.dim());
                }
                let line = cell.get(line_index).cloned().unwrap_or_default();
                let padding = column_width.saturating_sub(line.width());
                spans.extend(line.spans);
                spans.push(Span::raw(" ".repeat(padding)));
            }
            lines.push(Line::from(spans));
        }
        let next_is_body = rows.get(index + 1).is_some_and(|next| !next.header);
        if row.header && next_is_body {
            let rule: Vec<String> = widths.iter().map(|column| "─".repeat(*column)).collect();
            let mut spans = prefix.to_vec();
            spans.push(rule.join("─┼─").dim());
            lines.push(Line::from(spans));
        }
    }
    lines
}

fn spans_width(spans: &[Span<'_>]) -> usize {
    spans.iter().map(Span::width).sum()
}

/// Accumulates the spans of one line.
struct LineBuilder {
    spans: Vec<Span<'static>>,
    prefix_len: usize,
    used: usize,
    available: usize,
}

impl LineBuilder {
    fn new(prefix: &[Span<'static>], width_limit: usize) -> Self {
        Self {
            spans: prefix.to_vec(),
            prefix_len: prefix.len(),
            used: 0,
            available: width_limit.saturating_sub(spans_width(prefix)).max(1),
        }
    }

    fn is_empty(&self) -> bool {
        self.spans.len() == self.prefix_len
    }

    fn push(&mut self, text: String, style: Style, text_width: usize) {
        self.used += text_width;
        let has_text = self.spans.len() > self.prefix_len;
        match self.spans.last_mut() {
            Some(last) if has_text && last.style == style => {
                last.content.to_mut().push_str(&text);
            }
            _ => self.spans.push(Span::styled(text, style)),
        }
    }

    fn finish(self) -> Line<'static> {
        Line::from(self.spans)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> Inline {
        Inline {
            text: text.to_owned(),
            style: TextStyle::default(),
            link: None,
        }
    }

    fn texts(lines: &[Line<'_>]) -> Vec<String> {
        lines.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn test_wrap_breaks_between_words() {
        let lines = wrap(
            &[plain("the quick brown fox jumps")],
            Style::new(),
            10,
            &[],
            &[],
        );
        assert_eq!(texts(&lines), ["the quick", "brown fox", "jumps"]);
    }

    #[test]
    fn test_wrap_keeps_styles_and_joins_words_across_inlines() {
        let bold = Inline {
            text: "bold".to_owned(),
            style: TextStyle {
                bold: true,
                ..TextStyle::default()
            },
            link: None,
        };
        let lines = wrap(
            &[plain("un"), bold, plain(" end")],
            Style::new(),
            20,
            &[],
            &[],
        );
        assert_eq!(texts(&lines), ["unbold end"]);
        assert_eq!(lines[0].spans[1].content, "bold");
        assert_eq!(lines[0].spans[1].style, Style::new().bold());
    }

    #[test]
    fn test_wrap_prefixes_breaks_and_long_words() {
        let lines = wrap(
            &[plain("• item\nabcdefghijkl")],
            Style::new(),
            8,
            &[Span::raw("> ")],
            &[Span::raw("  ")],
        );
        assert_eq!(texts(&lines), ["> • item", "  abcdef", "  ghijkl"]);
        assert_eq!(texts(&wrap(&[], Style::new(), 8, &[], &[])), [""]);
    }

    #[test]
    fn test_wrap_measures_wide_characters_and_keeps_nbsp() {
        let lines = wrap(
            &[plain("日本語 text 10\u{a0}km")],
            Style::new(),
            8,
            &[],
            &[],
        );
        assert_eq!(texts(&lines), ["日本語", "text", "10 km"]);
    }

    #[test]
    fn test_preformatted_keeps_spaces_and_cuts() {
        let lines = preformatted(&[plain("a  b\n\tcdefgh")], Style::new(), 4, &[]);
        assert_eq!(texts(&lines), ["a  b", " cde", "fgh"]);
    }

    #[test]
    fn test_table_columns_fit_and_header_rule() {
        let rows = vec![
            TableRow {
                header: true,
                cells: vec!["Name".into(), "Role".into()],
            },
            TableRow {
                header: false,
                cells: vec!["Paul".into(), "Duke of Arrakis".into()],
            },
        ];
        let lines = texts(&table(&rows, 20, &[]));
        assert_eq!(lines[0], "Name │ Role         ");
        assert_eq!(lines[1], format!("{}┼{}", "─".repeat(5), "─".repeat(14)));
        assert_eq!(lines[2], "Paul │ Duke of      ");
        assert_eq!(lines[3], "     │ Arrakis      ");
        let narrow = texts(&table(&rows, 6, &[]));
        assert_eq!(narrow[0], "Name ·");
    }

    #[test]
    fn test_inline_styles() {
        let style = TextStyle {
            italic: true,
            strike: true,
            code: true,
            superscript: true,
            ..TextStyle::default()
        };
        let mapped = inline_style(style, true);
        assert_eq!(
            mapped,
            Style::new()
                .italic()
                .underlined()
                .crossed_out()
                .magenta()
                .dim()
        );
    }
}
