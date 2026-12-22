//! Rendering of the detail pane next to the book table: the cover, the
//! metadata, the files and the synopsis of the selected book.

use exlibrust_core::Book;
use ratatui::{
    Frame,
    layout::{Constraint, Flex, Layout, Rect},
    style::Stylize,
    text::{Line, Text},
    widgets::{Block, Paragraph, Wrap},
};
use ratatui_image::{Resize, StatefulImage};

use super::{
    App,
    synopsis::synopsis_lines,
    view::{FIELD_NAMES, human_size, media_kind_name},
};
use crate::theme::Themed;

/// Tallest cover, in rows.
const COVER_MAX_HEIGHT: u16 = 18;
/// Width of the labels in the detail pane.
const LABEL_WIDTH: usize = 10;

impl App {
    pub(super) fn render_detail(&self, frame: &mut Frame, area: Rect) {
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
