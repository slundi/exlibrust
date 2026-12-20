//! Rendering of the readers: text column or page picture, title and status
//! lines, thumbnail strip and popups.

use ratatui::{
    Frame,
    layout::{Constraint, Flex, Layout, Rect},
    style::{Style, Stylize},
    text::{Line, Span},
    widgets::{List, ListItem, ListState, Paragraph},
};
use ratatui_image::Image;

use super::{
    Common, Overlay, Reader,
    comic::{ComicReader, SLOT_COLUMNS, STRIP_ROWS},
    epub::{EpubReader, ImageState},
    layout::RowContent,
};
use crate::{
    app::{
        popup::{open_popup, popup},
        view::{key_hints, render_input},
    },
    worker::Picture,
};

const EPUB_KEYS: &[(&str, &str)] = &[
    ("Space l j → ↓ PgDn", "next page"),
    ("h k ← ↑ PgUp ⌫", "previous page"),
    ("]  [", "next / previous chapter"),
    ("g G Home End", "start / end of the book"),
    ("t", "table of contents"),
    ("/  n  N", "search, next / previous match"),
    ("m  b", "add bookmark / bookmarks (d removes)"),
    ("+  -", "wider / narrower text"),
    ("q  Esc", "back to the library"),
];
const COMIC_KEYS: &[(&str, &str)] = &[
    ("Space PgDn  →", "next page (← in manga order)"),
    ("PgUp ⌫  ←", "previous page (→ in manga order)"),
    ("j k ↓ ↑", "scroll, or turn the page at the edge"),
    ("h l", "scroll sideways"),
    ("f", "fit page / width / height"),
    ("+  -  0", "zoom in / out / reset"),
    ("d", "double pages"),
    ("r", "toggle manga order (right to left)"),
    ("t", "thumbnails"),
    ("g  Home End", "go to page / first / last"),
    ("m  b", "add bookmark / bookmarks (d removes)"),
    ("q  Esc", "back to the library"),
];
const PAGE_HINTS: &[(&str, &str)] = &[("q", "close"), ("?", "help")];
const LIST_HINTS: &[(&str, &str)] = &[("Enter", "go"), ("Esc", "close")];
const BOOKMARK_HINTS: &[(&str, &str)] = &[("Enter", "go"), ("d", "remove"), ("Esc", "close")];

impl Reader {
    /// Renders the reader over the whole frame.
    pub fn render(&self, frame: &mut Frame) {
        match self {
            Self::Epub(reader) => reader.render(frame),
            Self::Comic(reader) => reader.render(frame),
        }
    }
}

impl EpubReader {
    fn render(&self, frame: &mut Frame) {
        let [title, body, status] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        let chapter_title = self.chapter_title(self.chapter);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                format!(" {} ", self.common.title).bold().cyan(),
                format!("· {chapter_title}").dim(),
            ])),
            title,
        );
        let geometry = self.geometry();
        let [column] = Layout::horizontal([Constraint::Length(geometry.width)])
            .flex(Flex::Center)
            .areas(body);
        match &self.loaded {
            None => frame.render_widget(Paragraph::new("Loading…".dim()).centered(), column),
            Some(loaded) => {
                for (index, row) in loaded.layout.page_rows(self.page).iter().enumerate() {
                    let offset = u16::try_from(index).unwrap_or(u16::MAX);
                    if offset >= column.height {
                        break;
                    }
                    let line_area = Rect::new(column.x, column.y + offset, column.width, 1);
                    if self.highlight == Some((self.chapter, row.block)) && column.x >= 2 {
                        let marker = Rect::new(column.x - 2, line_area.y, 1, 1);
                        frame.render_widget(Paragraph::new("▌".cyan()), marker);
                    }
                    match &row.content {
                        RowContent::Text(line) => {
                            frame.render_widget(Paragraph::new(line.clone()), line_area);
                        }
                        RowContent::Image { href, size } => {
                            let height = size.1.min(column.height - offset);
                            let [area] = Layout::horizontal([Constraint::Length(size.0)])
                                .flex(Flex::Center)
                                .areas(Rect::new(column.x, line_area.y, column.width, height));
                            match self.images.get(&(href.clone(), *size)) {
                                Some(ImageState::Ready(picture)) => {
                                    render_picture(frame, picture, area);
                                }
                                // Placeholders use the whole column width.
                                Some(ImageState::Failed) => frame.render_widget(
                                    Paragraph::new("[image]".dim().italic()).centered(),
                                    line_area,
                                ),
                                _ => frame.render_widget(
                                    Paragraph::new("Loading image…".dim()).centered(),
                                    line_area,
                                ),
                            }
                        }
                        RowContent::Covered | RowContent::Blank => {}
                    }
                }
            }
        }
        let (_, fraction) = self.position();
        let location = match &self.loaded {
            Some(loaded) => format!(
                "Chapter {}/{} · page {}/{}",
                self.chapter + 1,
                self.chapters.len(),
                self.page + 1,
                loaded.layout.page_count()
            ),
            None => format!("Chapter {}/{}", self.chapter + 1, self.chapters.len()),
        };
        render_status(frame, &self.common, &location, fraction, status);
        self.render_overlay(frame, body);
    }

    fn render_overlay(&self, frame: &mut Frame, area: Rect) {
        match &self.common.overlay {
            Overlay::Toc { selected } => {
                let items = self
                    .toc
                    .iter()
                    .map(|entry| {
                        let indent = "  ".repeat(entry.depth);
                        let line = format!("{indent}{}", entry.label);
                        if entry.chapter == Some(self.chapter) {
                            Line::from(line.bold())
                        } else {
                            Line::from(line)
                        }
                    })
                    .collect();
                render_list(frame, area, " Contents ", items, *selected, LIST_HINTS);
            }
            Overlay::SearchInput(input) => {
                let rect = popup(area, area.width.saturating_sub(4).min(60), 3);
                let inner = open_popup(frame, rect, " Search in the book ");
                render_input(frame, "/", input, inner);
            }
            Overlay::SearchResults { selected } => {
                let hits = self.search.as_ref().map_or(&[][..], |search| &search.hits);
                let items = hits
                    .iter()
                    .map(|hit| {
                        Line::from(vec![
                            format!("{} ", self.chapter_title(hit.chapter)).cyan(),
                            hit.snippet.clone().into(),
                        ])
                    })
                    .collect();
                render_list(
                    frame,
                    area,
                    " Search results ",
                    items,
                    *selected,
                    LIST_HINTS,
                );
            }
            Overlay::Bookmarks { selected } => {
                render_bookmarks(frame, area, &self.common, *selected);
            }
            Overlay::Help => render_help(frame, area, EPUB_KEYS),
            Overlay::None | Overlay::GoTo(_) => {}
        }
    }
}

impl ComicReader {
    fn render(&self, frame: &mut Frame) {
        let strip_rows = if self.thumbnails.is_some() {
            STRIP_ROWS
        } else {
            0
        };
        let [view, strip, status] = Layout::vertical([
            Constraint::Fill(1),
            Constraint::Length(strip_rows),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        match &self.picture {
            Some(picture) => {
                let size = picture.0.size();
                let [row] = Layout::vertical([Constraint::Length(size.height)])
                    .flex(Flex::Center)
                    .areas(view);
                let [area] = Layout::horizontal([Constraint::Length(size.width)])
                    .flex(Flex::Center)
                    .areas(row);
                render_picture(frame, picture, area);
            }
            None => {
                let text = if self.failed {
                    "This page cannot be displayed".red()
                } else {
                    "Loading…".dim()
                };
                let [row] = Layout::vertical([Constraint::Length(1)])
                    .flex(Flex::Center)
                    .areas(view);
                frame.render_widget(Paragraph::new(text).centered(), row);
            }
        }
        if self.thumbnails.is_some() {
            self.render_strip(frame, strip);
        }

        let pages = match self.shown.as_slice() {
            [first, second] => format!("pages {}-{}", first + 1, second + 1),
            _ => format!("page {}", self.page + 1),
        };
        let mut location = format!("{pages}/{} · {}", self.pages, self.fit.name());
        if self.zoom != 100 {
            location.push_str(&format!(" · {}%", self.zoom));
        }
        if self.right_to_left {
            location.push_str(" · manga");
        }
        if self.loading && self.picture.is_some() {
            location.push_str(" · loading…");
        }
        let (_, fraction) = self.position();
        render_status(frame, &self.common, &location, fraction, status);

        match &self.common.overlay {
            Overlay::GoTo(input) => {
                let rect = popup(view, view.width.saturating_sub(4).min(40), 3);
                let inner = open_popup(frame, rect, " Go to page ");
                render_input(frame, "> ", input, inner);
            }
            Overlay::Bookmarks { selected } => {
                render_bookmarks(frame, view, &self.common, *selected);
            }
            Overlay::Help => render_help(frame, view, COMIC_KEYS),
            _ => {}
        }
    }

    fn render_strip(&self, frame: &mut Frame, area: Rect) {
        let Some(thumbnails) = &self.thumbnails else {
            return;
        };
        let mut pages: Vec<usize> = self.strip_pages().collect();
        if self.right_to_left {
            pages.reverse();
        }
        let width = u16::try_from(pages.len())
            .unwrap_or(u16::MAX)
            .saturating_mul(SLOT_COLUMNS);
        let [strip] = Layout::horizontal([Constraint::Length(width)])
            .flex(Flex::Center)
            .areas(area);
        for (slot, page) in pages.into_iter().enumerate() {
            let left = strip.x + u16::try_from(slot).unwrap_or(0) * SLOT_COLUMNS;
            if left + SLOT_COLUMNS > strip.right() {
                break;
            }
            let image_area = Rect::new(left + 1, strip.y, SLOT_COLUMNS - 2, STRIP_ROWS - 2);
            if let Some(Some(picture)) = thumbnails.get(&page) {
                let size = picture.0.size();
                let [centred] = Layout::horizontal([Constraint::Length(size.width)])
                    .flex(Flex::Center)
                    .areas(image_area);
                render_picture(frame, picture, centred);
            }
            let current = self.shown.contains(&page) || page == self.page;
            let label = format!("{}", page + 1);
            let label = if current {
                label.bold().reversed()
            } else {
                label.dim()
            };
            let label_area = Rect::new(left, strip.y + STRIP_ROWS - 1, SLOT_COLUMNS, 1);
            frame.render_widget(Paragraph::new(label).centered(), label_area);
        }
    }
}

fn render_picture(frame: &mut Frame, picture: &Picture, area: Rect) {
    frame.render_widget(Image::new(&picture.0), area);
}

/// Status line: message or location on the left, percentage and key hints
/// on the right.
fn render_status(frame: &mut Frame, common: &Common, location: &str, fraction: f32, area: Rect) {
    let mut hints = key_hints(PAGE_HINTS);
    let percent = format!("{:.0}% ", fraction * 100.0);
    hints.spans.insert(0, percent.bold());
    let width = u16::try_from(hints.width()).unwrap_or(u16::MAX);
    let [left, right] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(width)]).areas(area);
    let mut spans = vec![Span::raw(" "), location.to_owned().dim()];
    if let Some((text, error)) = &common.status {
        spans.push(Span::raw("  "));
        spans.push(if *error {
            text.clone().red()
        } else {
            text.clone().green()
        });
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), left);
    frame.render_widget(Paragraph::new(hints), right);
}

fn render_bookmarks(frame: &mut Frame, area: Rect, common: &Common, selected: usize) {
    let items = common
        .bookmarks
        .iter()
        .map(|bookmark| Line::from(bookmark.label.clone()))
        .collect();
    render_list(frame, area, " Bookmarks ", items, selected, BOOKMARK_HINTS);
}

/// A scrolling list popup with key hints on its last line.
fn render_list(
    frame: &mut Frame,
    area: Rect,
    title: &'static str,
    items: Vec<Line<'static>>,
    selected: usize,
    hints: &[(&'static str, &'static str)],
) {
    let height = u16::try_from(items.len() + 3)
        .unwrap_or(u16::MAX)
        .min(area.height.saturating_sub(2));
    let rect = popup(area, area.width.saturating_sub(4).min(80), height);
    let inner = open_popup(frame, rect, title);
    let [list_area, hint_area] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(inner);
    let list = List::new(items.into_iter().map(ListItem::new))
        .highlight_style(Style::new().reversed())
        .highlight_symbol("▌");
    let mut state = ListState::default().with_selected(Some(selected));
    frame.render_stateful_widget(list, list_area, &mut state);
    frame.render_widget(Paragraph::new(key_hints(hints)), hint_area);
}

fn render_help(frame: &mut Frame, area: Rect, keys: &[(&str, &str)]) {
    let height = u16::try_from(keys.len() + 2).unwrap_or(u16::MAX);
    let inner = open_popup(
        frame,
        popup(area, area.width.saturating_sub(4).min(72), height),
        " Reader keys ",
    );
    let lines: Vec<Line<'_>> = keys
        .iter()
        .map(|(keys, action)| {
            Line::from(vec![format!("{keys:<20}").bold().cyan(), (*action).into()])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}
