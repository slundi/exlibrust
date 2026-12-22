//! Rendering of the application state: title, book table, status and help
//! lines, popups (the detail pane is in `detail_view`).

use exlibrust_core::{
    BookFormat, BookSummary, FieldSet, ImportStage, LibraryMode, MediaKind, SortKey,
};
use ratatui::{
    Frame,
    layout::{Constraint, Flex, Layout, Margin, Position, Rect},
    style::Stylize,
    text::{Line, Span},
    widgets::{Block, Paragraph, Row, Table, TableState},
};

use super::{App, Mode, display_title, plural};
use crate::{
    input::Input,
    keymap::{self, LibraryAction},
    mouse::Target,
    theme::{Themed, theme},
};

/// Minimum width for the detail pane to appear next to the table.
const DETAIL_MIN_WIDTH: u16 = 80;
/// Columns of the book table: title, author, series, format, language.
const COLUMNS: [Constraint; 5] = [
    Constraint::Fill(4),
    Constraint::Fill(3),
    Constraint::Fill(3),
    Constraint::Length(4),
    Constraint::Length(4),
];
/// Sort key of each column of [`COLUMNS`], for clicks on the headings.
const SORTED_COLUMNS: [Option<SortKey>; 5] = [
    Some(SortKey::Title),
    Some(SortKey::Author),
    Some(SortKey::Series),
    None,
    None,
];

/// Status-line hints of the library screen.
const BROWSE_HINTS: &[(LibraryAction, &str)] = &[
    (LibraryAction::Quit, "quit"),
    (LibraryAction::Open, "read"),
    (LibraryAction::Help, "help"),
    (LibraryAction::Search, "search"),
    (LibraryAction::Mark, "mark"),
    (LibraryAction::Import, "import"),
    (LibraryAction::Edit, "edit"),
    (LibraryAction::Remove, "remove"),
    (LibraryAction::Sort, "sort"),
    (LibraryAction::CheckFiles, "check files"),
    (LibraryAction::Send, "send"),
];
const SEARCH_KEYS: &[(&str, &str)] = &[("Enter", "keep filter"), ("Esc", "clear"), ("↑↓", "move")];
const IMPORT_KEYS: &[(&str, &str)] = &[("Tab", "complete"), ("Enter", "import"), ("Esc", "cancel")];
/// [`IMPORT_KEYS`] of a managed library, which can also import in place.
const MANAGED_IMPORT_KEYS: &[(&str, &str)] = &[
    ("Tab", "complete"),
    ("^r", "copy / leave in place"),
    ("Enter", "import"),
    ("Esc", "cancel"),
];
const EDIT_KEYS: &[(&str, &str)] = &[("Enter", "save"), ("Tab ↑↓", "field"), ("Esc", "cancel")];
const BULK_EDIT_KEYS: &[(&str, &str)] = &[
    ("Enter", "save"),
    ("Tab ↑↓", "field"),
    ("^d", "clear on every book"),
    ("Esc", "cancel"),
];
pub(super) const CONFIRM_KEYS: &[(&str, &str)] = &[
    ("y", "remove, keep files"),
    ("D", "remove and delete files"),
    ("n", "cancel"),
];
pub(super) const WRITE_KEYS: &[(&str, &str)] = &[("y", "write into the file"), ("n", "cancel")];
const HELP_KEYS: &[(&str, &str)] = &[("any key", "close")];
const SEND_KEYS: &[(&str, &str)] = &[
    ("Enter", "send"),
    ("j k", "e-reader"),
    ("o x f", "options"),
    ("i", "choose images"),
    ("r", "rescan"),
    ("Esc", "cancel"),
];
const DEVICE_KEYS: &[(&str, &str)] = &[
    ("Tab", "next e-reader"),
    ("j k", "move"),
    ("d", "delete from the e-reader"),
    ("r", "rescan"),
    ("Esc", "close"),
];
/// Field names for the "Locked" line of the detail pane.
pub(crate) const FIELD_NAMES: [(FieldSet, &str); 9] = [
    (FieldSet::TITLE, "title"),
    (FieldSet::AUTHORS, "authors"),
    (FieldSet::SERIES, "series"),
    (FieldSet::LANGUAGE, "language"),
    (FieldSet::PUBLISHER, "publisher"),
    (FieldSet::YEAR, "year"),
    (FieldSet::ISBN, "ISBN"),
    (FieldSet::TAGS, "tags"),
    (FieldSet::SYNOPSIS, "synopsis"),
];

impl App {
    /// Renders the current state.
    pub fn view(&self, frame: &mut Frame) {
        self.hits.clear();
        if let Mode::Reader(reader) = &self.mode {
            reader.render(frame);
            return;
        }
        let [main, status, help] = Layout::vertical([
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        let block = Block::bordered().title(self.title_line());
        if self.books.is_empty() && self.query.search.is_none() {
            let import = self.keymap.library.first(LibraryAction::Import);
            render_empty(frame, block, main, import);
        } else if main.width >= DETAIL_MIN_WIDTH {
            let [table, detail] =
                Layout::horizontal([Constraint::Fill(3), Constraint::Fill(2)]).areas(main);
            self.render_table(frame, block, table);
            self.render_detail(frame, detail);
        } else {
            self.render_table(frame, block, main);
        }
        self.render_status(frame, status);
        let keys = self.mode_keys();
        frame.render_widget(Paragraph::new(key_hints(&keys)), help);
        self.hits.hints(help, &keys);
        self.render_popup(frame, main);
    }

    fn title_line(&self) -> Line<'static> {
        let mut spans = vec![" exlibrust ".bold().accent()];
        if !self.library.is_empty() {
            spans.push(format!("{} ", self.library).muted());
        }
        let count = self.books.len();
        let arrow = if self.query.descending { "▼" } else { "▲" };
        spans.push(
            format!(
                "· {count} {} · by {} {arrow} ",
                plural(count, "book"),
                sort_name(self.query.sort)
            )
            .muted(),
        );
        if !self.marked.is_empty() {
            spans.push(format!("· {} marked ", self.marked.len()).bold().accent());
        }
        Line::from(spans)
    }

    fn render_table(&self, frame: &mut Frame, block: Block<'_>, area: Rect) {
        let arrow = if self.query.descending {
            " ▼"
        } else {
            " ▲"
        };
        let heading = |name: &'static str, key: Option<SortKey>| {
            if key == Some(self.query.sort) {
                format!("{name}{arrow}")
            } else {
                name.to_owned()
            }
        };
        let header = Row::new([
            heading("Title", Some(SortKey::Title)),
            heading("Author", Some(SortKey::Author)),
            heading("Series", Some(SortKey::Series)),
            heading("Fmt", None),
            heading("Lang", None),
        ])
        .bold();
        let rows = self
            .books
            .iter()
            .map(|book| book_row(book, self.marked.contains(&book.id)));
        let table = Table::new(rows, COLUMNS)
            .header(header)
            .block(block)
            .row_highlight_style(theme().selection)
            .highlight_symbol("▌");
        let mut state = TableState::new()
            .with_offset(self.offset.get())
            .with_selected(self.selected);
        frame.render_stateful_widget(table, area, &mut state);
        self.offset.set(state.offset());
        // Borders and header.
        self.page.set(usize::from(area.height.saturating_sub(3)));
        self.table_targets(area.inner(Margin::new(1, 1)), state.offset());

        if self.books.is_empty() {
            let inner = area.inner(Margin::new(1, 2));
            let message = Paragraph::new("No book matches the search.".muted()).centered();
            frame.render_widget(message, inner);
        }
    }

    /// Clicks on the table drawn in `inner` (inside its border) from book
    /// `offset`: a heading sorts by its column, a row selects its book.
    fn table_targets(&self, inner: Rect, offset: usize) {
        // As the table lays out its columns: the highlight symbol's column
        // first while a book is selected, one cell between columns.
        let symbol = u16::from(self.selected.is_some());
        let columns = Layout::horizontal(COLUMNS).spacing(1).split(Rect {
            x: inner.x.saturating_add(symbol),
            width: inner.width.saturating_sub(symbol),
            ..inner
        });
        for (column, key) in columns.iter().zip(SORTED_COLUMNS) {
            if let Some(key) = key {
                self.hits.add(
                    Rect {
                        height: 1,
                        ..*column
                    }
                    .intersection(inner),
                    Target::Sort(key),
                );
            }
        }
        let body = Rect {
            y: inner.y.saturating_add(1),
            height: inner.height.saturating_sub(1),
            ..inner
        };
        self.hits.rows(body, offset, self.books.len(), Target::Book);
    }

    fn render_status(&self, frame: &mut Frame, area: Rect) {
        let count = format!(
            " {} {} ",
            self.books.len(),
            plural(self.books.len(), "book")
        );
        let width = u16::try_from(count.len()).unwrap_or(u16::MAX);
        let [left, right] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(width)]).areas(area);
        frame.render_widget(Paragraph::new(count.muted()), right);
        if let Mode::Search(input) = &self.mode {
            let text = render_input(frame, "/", input, left);
            self.hits.add(text, Target::Input);
            return;
        }
        let mut spans = Vec::new();
        if let Some(progress) = &self.progress {
            let text = match progress.stage {
                ImportStage::Scanning => "Importing: scanning… ".to_owned(),
                ImportStage::Reading => {
                    format!("Importing: reading {}/{} ", progress.done, progress.total)
                }
                ImportStage::Saving => {
                    format!("Importing: saving {}/{} ", progress.done, progress.total)
                }
            };
            spans.push(text.accent());
        }
        if let Some(text) = self.send_status() {
            spans.push(text.accent());
        }
        if let Some(text) = self.fetch_status() {
            spans.push(text.accent());
        }
        if let Some(text) = self.scan_status() {
            spans.push(text.accent());
        }
        if let Some((done, total)) = self.writing {
            spans.push(format!("Writing metadata {done}/{total} ").accent());
        }
        if let Some(status) = &self.status {
            let text = Span::from(status.text.clone());
            spans.push(if status.error {
                text.error()
            } else {
                text.success()
            });
        } else if spans.is_empty() && self.query.search.is_some() {
            let search = self.query.search.as_deref().unwrap_or_default();
            spans.push(format!("Filter: {search}").muted());
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), left);
    }

    fn mode_keys(&self) -> Vec<(String, &'static str)> {
        let fixed: &[(&str, &'static str)] = match self.mode {
            Mode::Browse => return keymap::hints(&self.keymap.library, BROWSE_HINTS),
            Mode::Search(_) => SEARCH_KEYS,
            Mode::Import { .. } if self.library_mode == LibraryMode::Managed => MANAGED_IMPORT_KEYS,
            Mode::Import { .. } => IMPORT_KEYS,
            Mode::Edit(_) => EDIT_KEYS,
            Mode::BulkEdit(_) => BULK_EDIT_KEYS,
            Mode::Rename(ref dialog) => return dialog.keys(),
            Mode::Duplicates(ref panel) if panel.confirm.is_some() => {
                super::duplicates_view::MERGE_KEYS
            }
            Mode::Duplicates(_) => super::duplicates_view::DUPLICATE_KEYS,
            Mode::Fetch(_) => super::fetch_view::FETCH_KEYS,
            Mode::ConfirmFetchMany { .. } => super::fetch_view::FETCH_MANY_KEYS,
            Mode::ConfirmRemove { .. } => CONFIRM_KEYS,
            Mode::ConfirmWrite { .. } | Mode::ConfirmWriteMany { .. } => WRITE_KEYS,
            Mode::Help => HELP_KEYS,
            Mode::Send(ref dialog) if dialog.choosing_images() => super::send_images::IMAGE_KEYS,
            Mode::Send(_) => SEND_KEYS,
            Mode::Devices(_) => DEVICE_KEYS,
            Mode::Reader(_) => &[],
        };
        fixed
            .iter()
            .map(|(key, action)| ((*key).to_owned(), *action))
            .collect()
    }
}

fn render_empty(frame: &mut Frame, block: Block<'_>, area: Rect, import: Option<String>) {
    let formats: Vec<_> = BookFormat::ALL
        .into_iter()
        .map(BookFormat::extension)
        .collect();
    let body = vec![
        Line::from("Your library is empty.".bold()),
        Line::from(format!("Supported formats: {}", formats.join(", ")).muted()),
        match import {
            Some(key) => Line::from(vec![
                "Press ".muted(),
                key.bold().accent(),
                " to import books.".muted(),
            ]),
            None => Line::from("Import books with `exlibrust import`.".muted()),
        },
    ];
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [centred] = Layout::vertical([Constraint::Length(3)])
        .flex(Flex::Center)
        .areas(inner);
    frame.render_widget(Paragraph::new(body).centered(), centred);
}

fn book_row(book: &BookSummary, marked: bool) -> Row<'_> {
    let mut title = Vec::with_capacity(3);
    if marked {
        title.push("● ".accent().bold());
    }
    if book.missing {
        title.push("! ".error().bold());
    }
    title.push(display_title(book).into());
    let title = Line::from(title);
    let series = match (&book.series, book.series_index) {
        (Some(series), Some(index)) => format!("{series} #{index}"),
        (Some(series), None) => series.clone(),
        (None, _) => String::new(),
    };
    Row::new(vec![
        title,
        Line::from(book.authors.join(", ")),
        Line::from(series),
        Line::from(book.format.map_or("", BookFormat::extension)),
        Line::from(book.language.clone().unwrap_or_default()),
    ])
}

/// Draws `prompt` and the visible part of `input` on the first line of `area`
/// and places the cursor; returns the area of the text (for clicks, which
/// [`Input::click`] places with the same width).
pub(crate) fn render_input(
    frame: &mut Frame,
    prompt: &'static str,
    input: &Input,
    area: Rect,
) -> Rect {
    let prompt_width = u16::try_from(prompt.chars().count()).unwrap_or(0);
    let width = area.width.saturating_sub(prompt_width + 1);
    let (text, column) = input.visible(width);
    let line = Line::from(vec![prompt.bold().accent(), text.into()]);
    frame.render_widget(Paragraph::new(line), area);
    frame.set_cursor_position(Position::new(area.x + prompt_width + column, area.y));
    Rect::new(
        area.x.saturating_add(prompt_width),
        area.y,
        width.min(area.width),
        area.height.min(1),
    )
}

pub(crate) fn key_hints<K: AsRef<str>>(keys: &[(K, &str)]) -> Line<'static> {
    let mut spans = vec![Span::from(" ")];
    for (key, action) in keys {
        spans.push(key.as_ref().to_owned().bold().accent());
        spans.push(format!(" {action}  ").muted());
    }
    Line::from(spans)
}

/// Lines of a key help popup: keys in a column, then what they do.
pub(crate) fn help_text(keys: &[(String, &'static str)]) -> Vec<Line<'static>> {
    let column = keys
        .iter()
        .map(|(keys, _)| keys.chars().count())
        .max()
        .unwrap_or(0)
        + 2;
    keys.iter()
        .map(|(keys, action)| {
            Line::from(vec![
                format!("{keys:<column$}").bold().accent(),
                Span::from(*action),
            ])
        })
        .collect()
}

fn sort_name(sort: SortKey) -> &'static str {
    match sort {
        SortKey::Title => "title",
        SortKey::Author => "author",
        SortKey::Series => "series",
        SortKey::Added => "date added",
    }
}

pub(crate) fn media_kind_name(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Book => "book",
        MediaKind::Comic => "comic",
        MediaKind::Manga => "manga",
    }
}

/// `1.5 MiB`-style size.
pub(crate) fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    #[allow(clippy::cast_precision_loss)] // display only
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_human_size_units() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1536), "1.5 KiB");
        assert_eq!(human_size(5 * 1024 * 1024), "5.0 MiB");
        assert_eq!(human_size(u64::MAX), "16777216.0 TiB");
    }

    #[test]
    fn test_names() {
        assert_eq!(sort_name(SortKey::Added), "date added");
        assert_eq!(media_kind_name(MediaKind::Manga), "manga");
        assert_eq!(media_kind_name(MediaKind::Comic), "comic");
    }
}
