//! Word wrapping of styled inline text and plain-text tables into terminal
//! lines (widths measured in cells, so wide characters count double). The
//! cells of each line that belong to a link are recorded, for mouse clicks.

use std::ops::Range;

use exlibrust_core::{Inline, TableRow, TextStyle};
use ratatui::{
    style::{Style, Stylize},
    text::{Line, Span},
};

/// Cells of a line that belong to a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSpan {
    /// Columns, from the start of the line.
    pub columns: Range<u16>,
    /// Link number, as given to [`wrap_linked`].
    pub link: usize,
}

/// A wrapped line and the links on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Wrapped {
    /// The line.
    pub line: Line<'static>,
    /// Cells of the line that belong to links.
    pub links: Vec<LinkSpan>,
}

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

/// Part of a word in one style and link.
#[derive(Debug)]
struct Part {
    text: String,
    style: Style,
    link: Option<usize>,
}

/// A word: consecutive non-space characters, possibly in several styles.
#[derive(Debug, Default)]
struct Word {
    parts: Vec<Part>,
    width: usize,
    space_before: bool,
}

impl Word {
    fn push(&mut self, character: char, style: Style, link: Option<usize>) {
        // No-break spaces keep words together but are drawn as spaces.
        let character = if character == '\u{a0}' {
            ' '
        } else {
            character
        };
        let mut buffer = [0; 4];
        self.width += width(character.encode_utf8(&mut buffer));
        match self.parts.last_mut() {
            Some(last) if last.style == style && last.link == link => last.text.push(character),
            _ => self.parts.push(Part {
                text: character.to_string(),
                style,
                link,
            }),
        }
    }

    fn first_link(&self) -> Option<usize> {
        self.parts.first().and_then(|part| part.link)
    }
}

enum Token {
    Word(Word),
    Break,
}

/// Link number of inline `index` (`links` may be shorter than the inlines).
fn link_of(links: &[Option<usize>], index: usize) -> Option<usize> {
    links.get(index).copied().flatten()
}

fn tokens(inlines: &[Inline], links: &[Option<usize>], base: Style) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut word = Word::default();
    let mut space = false;
    let finish = |word: &mut Word, tokens: &mut Vec<Token>| {
        if !word.parts.is_empty() {
            tokens.push(Token::Word(std::mem::take(word)));
        }
    };
    for (index, inline) in inlines.iter().enumerate() {
        let style = base.patch(inline_style(inline.style, inline.link.is_some()));
        let link = link_of(links, index);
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
                    word.push(other, style, link);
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
    lines_only(wrap_linked(inlines, &[], base, width_limit, (first, rest)))
}

fn lines_only(wrapped: Vec<Wrapped>) -> Vec<Line<'static>> {
    wrapped.into_iter().map(|wrapped| wrapped.line).collect()
}

/// [`wrap`], recording where the links are: `links[i]` is the link number
/// of `inlines[i]` (`None`, or missing, for plain text). A space between
/// two words of one link belongs to it. `prefixes`: first and following
/// line prefixes.
pub fn wrap_linked(
    inlines: &[Inline],
    links: &[Option<usize>],
    base: Style,
    width_limit: usize,
    (first, rest): (&[Span<'static>], &[Span<'static>]),
) -> Vec<Wrapped> {
    let mut lines = Vec::new();
    let mut builder = LineBuilder::new(first, width_limit);
    for token in tokens(inlines, links, base) {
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
                    for part in word.parts {
                        for character in part.text.chars() {
                            let mut buffer = [0; 4];
                            let character_width = width(character.encode_utf8(&mut buffer));
                            if builder.used + character_width > builder.available
                                && !builder.is_empty()
                            {
                                lines.push(builder.finish());
                                builder = LineBuilder::new(rest, width_limit);
                            }
                            let text = character.to_string();
                            builder.push(text, part.style, character_width, part.link);
                        }
                    }
                } else {
                    if !builder.is_empty() && word.space_before {
                        let link = builder.open_link().filter(|&link| {
                            // Same link on both sides: the space is part of it.
                            word.first_link() == Some(link)
                        });
                        builder.push(" ".to_owned(), base, 1, link);
                    }
                    for part in word.parts {
                        let text_width = width(&part.text);
                        builder.push(part.text, part.style, text_width, part.link);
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
#[cfg(test)]
pub fn preformatted(
    inlines: &[Inline],
    base: Style,
    width_limit: usize,
    prefix: &[Span<'static>],
) -> Vec<Line<'static>> {
    lines_only(preformatted_linked(inlines, &[], base, width_limit, prefix))
}

/// [`preformatted`], recording where the links are (as [`wrap_linked`]).
pub fn preformatted_linked(
    inlines: &[Inline],
    links: &[Option<usize>],
    base: Style,
    width_limit: usize,
    prefix: &[Span<'static>],
) -> Vec<Wrapped> {
    let mut lines = Vec::new();
    let mut builder = LineBuilder::new(prefix, width_limit);
    for (index, inline) in inlines.iter().enumerate() {
        let style = base.patch(inline_style(inline.style, inline.link.is_some()));
        let link = link_of(links, index);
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
            builder.push(character.to_string(), style, character_width, link);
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
    prefix_width: usize,
    used: usize,
    available: usize,
    links: Vec<LinkSpan>,
}

/// A column as stored in [`LinkSpan`] (lines are far narrower than 65535).
fn column(cells: usize) -> u16 {
    u16::try_from(cells).unwrap_or(u16::MAX)
}

impl LineBuilder {
    fn new(prefix: &[Span<'static>], width_limit: usize) -> Self {
        let prefix_width = spans_width(prefix);
        Self {
            spans: prefix.to_vec(),
            prefix_len: prefix.len(),
            prefix_width,
            used: 0,
            available: width_limit.saturating_sub(prefix_width).max(1),
            links: Vec::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.spans.len() == self.prefix_len
    }

    /// Link of the last cell pushed, if any.
    fn open_link(&self) -> Option<usize> {
        let end = column(self.prefix_width + self.used);
        self.links
            .last()
            .filter(|last| last.columns.end == end)
            .map(|last| last.link)
    }

    fn push(&mut self, text: String, style: Style, text_width: usize, link: Option<usize>) {
        if let Some(link) = link {
            let start = column(self.prefix_width + self.used);
            let end = column(self.prefix_width + self.used + text_width);
            match self.links.last_mut() {
                Some(last) if last.link == link && last.columns.end == start => {
                    last.columns.end = end;
                }
                _ => self.links.push(LinkSpan {
                    columns: start..end,
                    link,
                }),
            }
        }
        self.used += text_width;
        let has_text = self.spans.len() > self.prefix_len;
        match self.spans.last_mut() {
            Some(last) if has_text && last.style == style => {
                last.content.to_mut().push_str(&text);
            }
            _ => self.spans.push(Span::styled(text, style)),
        }
    }

    fn finish(self) -> Wrapped {
        Wrapped {
            line: Line::from(self.spans),
            links: self.links,
        }
    }
}
