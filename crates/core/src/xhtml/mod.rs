//! XHTML content documents → [`Document`].
//!
//! Strict XML parsing with `quick-xml` (no DTD, so no entity expansion
//! attacks); HTML named entities (`&nbsp;`, `&mdash;`…) are resolved from the
//! HTML5 table. Mismatched end tags are tolerated; on a hard XML error the
//! part read so far is kept and the document is marked truncated.

use std::{collections::HashMap, mem};

use quick_xml::{
    Reader,
    escape::{resolve_html5_entity, resolve_predefined_entity},
    events::{BytesRef, BytesStart, Event},
};

use crate::document::{Block, BlockKind, Document, Inline, TableRow, TextStyle};

/// Bullets by list depth.
const BULLETS: [&str; 3] = ["•", "◦", "▪"];

/// Parses an XHTML document. Never fails: malformed input yields what could
/// be read, with [`Document::truncated`] set.
pub(crate) fn parse(xhtml: &str) -> Document {
    let mut reader = Reader::from_str(xhtml.trim_start_matches('\u{feff}'));
    let config = reader.config_mut();
    config.check_end_names = false;
    config.allow_unmatched_ends = true;
    config.allow_dangling_amp = true;
    config.expand_empty_elements = true;

    let mut builder = Builder::default();
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => builder.start(&element),
            Ok(Event::End(element)) => {
                builder.end(&element.local_name().as_ref().to_ascii_lowercase());
            }
            Ok(Event::Text(text)) => builder.text(&text.xml10_content()),
            Ok(Event::CData(data)) => builder.text(&data.xml10_content()),
            Ok(Event::GeneralRef(reference)) => {
                if let Some(resolved) = resolve_reference(&reference) {
                    builder.text(&resolved);
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(error) => {
                log::warn!(
                    "malformed XHTML at byte {}, keeping the start: {error}",
                    reader.error_position()
                );
                builder.truncated = true;
                break;
            }
        }
    }
    builder.finish()
}

/// Effect of an open element, undone when it closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opened {
    /// No effect (inline span, unknown element).
    Plain,
    /// Block boundary (`<p>`, `<div>`…).
    Block,
    /// Content ignored (`<head>`, `<script>`…).
    Skip,
    /// Text ignored but images kept (`<svg>`).
    NoText,
    Bold,
    Italic,
    Code,
    Strike,
    Underline,
    Superscript,
    Subscript,
    /// `<a href>`; the previous link is restored on close.
    Link,
    Heading,
    List,
    Item,
    Quote,
    Pre,
    Table,
    Row,
    Cell,
}

#[derive(Debug)]
struct ListState {
    ordered: bool,
    next: u32,
}

#[derive(Debug, Default)]
struct Builder {
    blocks: Vec<Block>,
    anchors: HashMap<String, usize>,
    inline: Vec<Inline>,
    /// Last character emitted was a (collapsible) space, or nothing yet in
    /// this block: leading and repeated spaces are dropped.
    last_space: bool,
    stack: Vec<(String, Opened)>,
    style_counts: [u16; 7],
    links: Vec<Option<String>>,
    skip_depth: usize,
    no_text_depth: usize,
    heading: Option<u8>,
    lists: Vec<ListState>,
    item_depth: usize,
    pending_marker: Option<String>,
    quote_depth: u8,
    pre_depth: usize,
    table: Option<Vec<TableRow>>,
    cell: Option<String>,
    truncated: bool,
}

impl Builder {
    fn start(&mut self, element: &BytesStart<'_>) {
        let name = element.local_name().as_ref().to_ascii_lowercase();
        if let Some(id) = attribute(element, "id") {
            let target = self.blocks.len();
            self.anchors.entry(id).or_insert(target);
        }
        if self.skip_depth > 0 {
            self.stack.push((name, Opened::Skip));
            self.skip_depth += 1;
            return;
        }
        let opened = match name.as_str() {
            "head" | "script" | "style" | "title" | "template" | "noscript" => {
                self.skip_depth += 1;
                Opened::Skip
            }
            "svg" => {
                self.no_text_depth += 1;
                Opened::NoText
            }
            "p" | "div" | "section" | "article" | "aside" | "header" | "footer" | "nav"
            | "main" | "figure" | "figcaption" | "address" | "center" | "hgroup" | "details"
            | "summary" | "dl" | "dt" | "dd" | "body" | "caption" => {
                self.flush();
                Opened::Block
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                self.heading = name[1..].parse().ok();
                Opened::Heading
            }
            "ul" | "ol" => {
                self.flush();
                let start = attribute(element, "start")
                    .and_then(|value| value.trim().parse().ok())
                    .unwrap_or(1);
                self.lists.push(ListState {
                    ordered: name == "ol",
                    next: start,
                });
                Opened::List
            }
            "li" => {
                self.flush();
                self.item_depth += 1;
                let depth = self.lists.len();
                self.pending_marker = Some(match self.lists.last_mut() {
                    Some(list) if list.ordered => {
                        let number = list.next;
                        list.next += 1;
                        format!("{number}.")
                    }
                    _ => BULLETS[depth.saturating_sub(1) % BULLETS.len()].to_owned(),
                });
                Opened::Item
            }
            "blockquote" => {
                self.flush();
                self.quote_depth = self.quote_depth.saturating_add(1);
                Opened::Quote
            }
            "pre" => {
                self.flush();
                self.pre_depth += 1;
                Opened::Pre
            }
            "hr" => {
                self.flush();
                self.push_block(BlockKind::Rule, Vec::new());
                Opened::Plain
            }
            "br" => {
                self.push_text("\n");
                self.last_space = true;
                Opened::Plain
            }
            "img" | "image" => {
                let href = attribute(element, "src")
                    .or_else(|| attribute(element, "href"))
                    .or_else(|| attribute(element, "xlink:href"));
                let alt = attribute(element, "alt").unwrap_or_default();
                if self.cell.is_some() {
                    self.push_text(&alt);
                } else if let Some(href) = href {
                    self.flush();
                    self.push_block(BlockKind::Image { href, alt }, Vec::new());
                }
                Opened::Plain
            }
            "table" => {
                self.flush();
                self.table = Some(Vec::new());
                Opened::Table
            }
            "tr" => {
                if let Some(rows) = &mut self.table {
                    rows.push(TableRow {
                        header: true,
                        cells: Vec::new(),
                    });
                }
                Opened::Row
            }
            "td" | "th" => {
                if name == "td"
                    && let Some(row) = self.table.as_mut().and_then(|rows| rows.last_mut())
                {
                    row.header = false;
                }
                self.inline.clear();
                self.last_space = true;
                self.cell = Some(String::new());
                Opened::Cell
            }
            "b" | "strong" => self.style(Opened::Bold),
            "i" | "em" | "cite" | "dfn" | "var" => self.style(Opened::Italic),
            "code" | "kbd" | "samp" | "tt" => self.style(Opened::Code),
            "s" | "strike" | "del" => self.style(Opened::Strike),
            "u" | "ins" => self.style(Opened::Underline),
            "sup" => self.style(Opened::Superscript),
            "sub" => self.style(Opened::Subscript),
            "a" => {
                self.links.push(attribute(element, "href"));
                Opened::Link
            }
            _ => Opened::Plain,
        };
        self.stack.push((name, opened));
    }

    fn style(&mut self, opened: Opened) -> Opened {
        if let Some(index) = style_index(opened) {
            self.style_counts[index] += 1;
        }
        opened
    }

    /// Closes the innermost open element named `name` and everything opened
    /// inside it; an end tag without a matching start is ignored.
    fn end(&mut self, name: &str) {
        let Some(position) = self.stack.iter().rposition(|(open, _)| open == name) else {
            return;
        };
        while self.stack.len() > position {
            if let Some((_, opened)) = self.stack.pop() {
                self.close(opened);
            }
        }
    }

    fn close(&mut self, opened: Opened) {
        match opened {
            Opened::Plain => {}
            Opened::Skip => self.skip_depth -= 1,
            Opened::NoText => self.no_text_depth -= 1,
            Opened::Block => self.flush(),
            Opened::Heading => {
                self.flush();
                self.heading = None;
            }
            Opened::List => {
                self.flush();
                self.lists.pop();
            }
            Opened::Item => {
                self.flush();
                self.item_depth -= 1;
                self.pending_marker = None;
            }
            Opened::Quote => {
                self.flush();
                self.quote_depth = self.quote_depth.saturating_sub(1);
            }
            Opened::Pre => {
                self.flush();
                self.pre_depth -= 1;
            }
            Opened::Table => {
                if let Some(rows) = self.table.take() {
                    let rows: Vec<TableRow> = rows
                        .into_iter()
                        .filter(|row| !row.cells.is_empty())
                        .collect();
                    if !rows.is_empty() {
                        self.push_block(BlockKind::Table { rows }, Vec::new());
                    }
                }
            }
            Opened::Row => {}
            Opened::Cell => {
                if let Some(mut text) = self.cell.take() {
                    text.extend(self.inline.drain(..).map(|inline| inline.text));
                    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    if let Some(row) = self.table.as_mut().and_then(|rows| rows.last_mut()) {
                        row.cells.push(text);
                    }
                }
                self.last_space = true;
            }
            Opened::Link => {
                self.links.pop();
            }
            style => {
                if let Some(index) = style_index(style) {
                    self.style_counts[index] -= 1;
                }
            }
        }
    }

    fn text(&mut self, text: &str) {
        if self.skip_depth > 0 || self.no_text_depth > 0 {
            return;
        }
        if self.pre_depth > 0 {
            self.push_text(text);
            return;
        }
        let mut collapsed = String::with_capacity(text.len());
        for character in text.chars() {
            // HTML white space only: a no-break space is kept.
            if matches!(character, ' ' | '\t' | '\n' | '\r' | '\u{c}') {
                if !self.last_space {
                    collapsed.push(' ');
                    self.last_space = true;
                }
            } else {
                collapsed.push(character);
                self.last_space = false;
            }
        }
        self.push_text(&collapsed);
    }

    /// Appends to the current inline run, merging with the last run when the
    /// style and link are the same.
    fn push_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let style = self.current_style();
        let link = self.links.iter().rev().find_map(Clone::clone);
        match self.inline.last_mut() {
            Some(last) if last.style == style && last.link == link => last.text.push_str(text),
            _ => self.inline.push(Inline {
                text: text.to_owned(),
                style,
                link,
            }),
        }
    }

    fn current_style(&self) -> TextStyle {
        let active =
            |opened: Opened| style_index(opened).is_some_and(|index| self.style_counts[index] > 0);
        TextStyle {
            bold: active(Opened::Bold),
            italic: active(Opened::Italic),
            code: active(Opened::Code),
            strike: active(Opened::Strike),
            underline: active(Opened::Underline),
            superscript: active(Opened::Superscript),
            subscript: active(Opened::Subscript),
        }
    }

    /// Ends the current block of text, if it has any.
    fn flush(&mut self) {
        if self.cell.is_some() {
            // Blocks inside a table cell only separate words.
            self.push_text(" ");
            self.last_space = true;
            return;
        }
        let mut content = mem::take(&mut self.inline);
        self.last_space = true;
        if self.pre_depth > 0 {
            // Like browsers, drop the newline right after `<pre>` and the
            // trailing blank lines.
            if let Some(first) = content.first_mut() {
                first.text = first.text.trim_start_matches(['\r', '\n']).to_owned();
            }
            if let Some(last) = content.last_mut() {
                last.text = last.text.trim_end().to_owned();
            }
        } else {
            // Line breaks at the very start or end only add blank lines.
            if let Some(first) = content.first_mut() {
                first.text = first.text.trim_start_matches(['\n', ' ']).to_owned();
            }
            if let Some(last) = content.last_mut() {
                last.text = last.text.trim_end_matches(['\n', ' ']).to_owned();
            }
        }
        content.retain(|inline| !inline.text.is_empty());
        if content.iter().all(|inline| inline.text.trim().is_empty()) {
            return;
        }
        let kind = if self.pre_depth > 0 {
            BlockKind::Preformatted
        } else if let Some(level) = self.heading {
            BlockKind::Heading(level)
        } else if self.item_depth > 0 {
            BlockKind::ListItem {
                marker: self.pending_marker.take(),
            }
        } else {
            BlockKind::Paragraph
        };
        self.push_block(kind, content);
    }

    fn push_block(&mut self, kind: BlockKind, content: Vec<Inline>) {
        self.blocks.push(Block {
            kind,
            content,
            list_depth: u8::try_from(self.lists.len()).unwrap_or(u8::MAX),
            quote_depth: self.quote_depth,
        });
    }

    fn finish(mut self) -> Document {
        // Close whatever malformed input left open.
        while let Some((_, opened)) = self.stack.pop() {
            self.close(opened);
        }
        self.flush();
        let count = self.blocks.len();
        // Anchors after the last block point to its end.
        for target in self.anchors.values_mut() {
            *target = (*target).min(count.saturating_sub(1));
        }
        Document {
            blocks: self.blocks,
            anchors: self.anchors,
            truncated: self.truncated,
        }
    }
}

fn style_index(opened: Opened) -> Option<usize> {
    Some(match opened {
        Opened::Bold => 0,
        Opened::Italic => 1,
        Opened::Code => 2,
        Opened::Strike => 3,
        Opened::Underline => 4,
        Opened::Superscript => 5,
        Opened::Subscript => 6,
        _ => return None,
    })
}

/// Value of the attribute with this qualified name (`"xlink:href"`), with
/// entities resolved.
fn attribute(element: &BytesStart<'_>, name: &str) -> Option<String> {
    element
        .attributes()
        .flatten()
        .find(|attribute| attribute.key.as_ref() == name)
        .and_then(|attribute| {
            attribute
                .normalized_value_with(quick_xml::XmlVersion::Implicit1_0, 4, html_entity)
                .ok()
                .map(|value| value.trim().to_owned())
        })
        .filter(|value| !value.is_empty())
}

fn html_entity(name: &str) -> Option<&'static str> {
    resolve_predefined_entity(name).or_else(|| resolve_html5_entity(name))
}

fn resolve_reference(reference: &BytesRef<'_>) -> Option<String> {
    if let Ok(Some(character)) = reference.resolve_char_ref() {
        return Some(character.to_string());
    }
    html_entity(reference.as_ref()).map(str::to_owned)
}

#[cfg(test)]
mod tests;
