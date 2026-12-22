//! Rendering of the application state: title, book table, detail pane with
//! cover, status and help lines, popups.

use exlibrust_core::{
    Book, BookFormat, BookSummary, FieldSet, ImportStage, LibraryMode, MediaKind, SortKey,
};
use ratatui::{
    Frame,
    layout::{Constraint, Flex, Layout, Position, Rect},
    style::Stylize,
    text::{Line, Span, Text},
    widgets::{Block, Paragraph, Row, Table, TableState, Wrap},
};
use ratatui_image::{Resize, StatefulImage};

use super::{App, Mode, display_title, plural, synopsis::synopsis_lines};
use crate::{
    input::Input,
    keymap::{self, LibraryAction},
    theme::{Themed, theme},
};

/// Minimum width for the detail pane to appear next to the table.
const DETAIL_MIN_WIDTH: u16 = 80;
/// Tallest cover, in rows.
const COVER_MAX_HEIGHT: u16 = 18;
/// Width of the labels in the detail pane.
const LABEL_WIDTH: usize = 10;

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
        frame.render_widget(Paragraph::new(key_hints(&self.mode_keys())), help);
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
        let table = Table::new(
            rows,
            [
                Constraint::Fill(4),
                Constraint::Fill(3),
                Constraint::Fill(3),
                Constraint::Length(4),
                Constraint::Length(4),
            ],
        )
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

        if self.books.is_empty() {
            let inner = area.inner(ratatui::layout::Margin::new(1, 2));
            let message = Paragraph::new("No book matches the search.".muted()).centered();
            frame.render_widget(message, inner);
        }
    }

    fn render_detail(&self, frame: &mut Frame, area: Rect) {
        let block = Block::bordered().title(" Details ".bold());
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let Some(book) = &self.detail else {
            if self.selected.is_some() {
                frame.render_widget(Paragraph::new("Loading…".muted()), inner);
            }
            return;
        };
        let cover_height = if book.has_cover {
            (inner.height / 2).min(COVER_MAX_HEIGHT)
        } else {
            1
        };
        let [cover_area, _, info_area] = Layout::vertical([
            Constraint::Length(cover_height),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(inner);
        self.render_cover(frame, book, cover_area);
        let info = Paragraph::new(detail_text(book)).wrap(Wrap { trim: false });
        frame.render_widget(info, info_area);
    }

    fn render_cover(&self, frame: &mut Frame, book: &Book, area: Rect) {
        // Only `view` borrows the cover, so this cannot fail in practice.
        let Ok(mut cover) = self.cover.try_borrow_mut() else {
            return;
        };
        match cover.as_mut() {
            Some(cover) if cover.id == book.id => {
                let resize = Resize::Fit(None);
                let area = match cover.protocol.size_for(resize.clone(), area.as_size()) {
                    Some(size) => {
                        let [centred] = Layout::horizontal([Constraint::Length(size.width)])
                            .flex(Flex::Center)
                            .areas(area);
                        centred
                    }
                    None => area,
                };
                let image = StatefulImage::default().resize(resize);
                frame.render_stateful_widget(image, area, &mut cover.protocol);
            }
            _ if book.has_cover => {}
            _ => frame.render_widget(Paragraph::new("No cover".muted()).centered(), area),
        }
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
            render_input(frame, "/", input, left);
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

fn detail_text(book: &Book) -> Text<'static> {
    let metadata = &book.metadata;
    let mut lines = vec![Line::from(
        metadata
            .title
            .clone()
            .unwrap_or_else(|| "Untitled".to_owned())
            .bold(),
    )];
    if !metadata.authors.is_empty() {
        lines.push(Line::from(
            format!("by {}", metadata.authors.join(", ")).italic(),
        ));
    }
    lines.push(Line::default());
    let mut field = |label: &str, value: String| {
        if !value.is_empty() {
            lines.push(Line::from(vec![
                format!("{label:<LABEL_WIDTH$}").muted(),
                value.into(),
            ]));
        }
    };
    let series = match (&metadata.series, metadata.series_index) {
        (Some(series), Some(index)) => format!("{series} #{index}"),
        (Some(series), None) => series.clone(),
        (None, _) => String::new(),
    };
    field("Series", series);
    field("Kind", media_kind_name(book.media_kind).to_owned());
    field("Language", metadata.language.clone().unwrap_or_default());
    field("Publisher", metadata.publisher.clone().unwrap_or_default());
    field(
        "Year",
        metadata
            .year
            .map(|year| year.to_string())
            .unwrap_or_default(),
    );
    field(
        "ISBN",
        metadata
            .isbn
            .as_ref()
            .map(|isbn| isbn.as_isbn13().to_owned())
            .unwrap_or_default(),
    );
    field("Tags", metadata.tags.join(", "));
    let locked: Vec<&str> = FIELD_NAMES
        .iter()
        .filter(|(set, _)| book.locked.contains(*set))
        .map(|(_, name)| *name)
        .collect();
    field("Locked", locked.join(", "));
    for file in &book.files {
        let mut spans = vec![
            format!("{:<LABEL_WIDTH$}", file.format.extension()).muted(),
            format!("{} ({})", file.path.display(), human_size(file.size)).into(),
        ];
        if file.missing {
            spans.push(" missing".error().bold());
        }
        lines.push(Line::from(spans));
    }
    if let Some(synopsis) = &metadata.synopsis {
        let synopsis = synopsis_lines(synopsis);
        if !synopsis.is_empty() {
            lines.push(Line::default());
            lines.extend(synopsis);
        }
    }
    Text::from(lines)
}

pub(crate) fn render_input(frame: &mut Frame, prompt: &'static str, input: &Input, area: Rect) {
    let prompt_width = u16::try_from(prompt.chars().count()).unwrap_or(0);
    let (text, column) = input.visible(area.width.saturating_sub(prompt_width + 1));
    let line = Line::from(vec![prompt.bold().accent(), text.into()]);
    frame.render_widget(Paragraph::new(line), area);
    frame.set_cursor_position(Position::new(area.x + prompt_width + column, area.y));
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
