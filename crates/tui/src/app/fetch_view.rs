//! Rendering of the candidate picker: the ranked candidates, the cover of
//! the highlighted one, and the metadata applying it gives (changed fields
//! marked, locked ones kept); the confirmation of a fetch on marked books.

use exlibrust_core::{BookMetadata, FieldSet, SearchQuery, matching::Scored};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Stylize,
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph, Wrap},
};
use ratatui_image::Image;

use super::{
    App,
    fetch::{COVER, CoverState, FetchPanel},
    plural,
    popup::{line, open_popup, popup},
    synopsis::synopsis_lines,
    view::key_hints,
};
use crate::{
    mouse::{Hits, Target},
    theme::{Themed, theme},
};

/// Keys of the picker.
pub(super) const FETCH_KEYS: &[(&str, &str)] = &[
    ("j k", "candidate"),
    ("Enter", "apply"),
    ("c", "use the cover"),
    ("r", "search again"),
    ("Esc", "close"),
];
/// Keys of the confirmation of a fetch on marked books.
pub(super) const FETCH_MANY_KEYS: &[(&str, &str)] = &[("y", "fetch"), ("n", "cancel")];

/// Display names of the providers.
pub(crate) fn provider_name(provider: &str) -> &str {
    match provider {
        "openlibrary" => "OpenLibrary",
        "googlebooks" => "Google Books",
        "comicvine" => "Comic Vine",
        "anilist" => "AniList",
        "mangadex" => "MangaDex",
        "jikan" => "MyAnimeList",
        other => other,
    }
}

impl App {
    pub(super) fn render_fetch(frame: &mut Frame, area: Rect, panel: &FetchPanel, hits: &Hits) {
        let rect = popup(
            area,
            area.width.saturating_sub(2),
            area.height.saturating_sub(1),
        );
        // As `open_popup`, with the book's title.
        let title = format!(" Metadata for “{}” ", panel.title);
        let block = Block::bordered().title(title.bold().accent());
        let inner = block.inner(rect);
        frame.render_widget(Clear, rect);
        frame.render_widget(block, rect);
        let Some(found) = &panel.found else {
            let line = match &panel.failed {
                Some(message) => Line::from(format!("The search failed: {message}").error()),
                None => Line::from("Asking the online databases…".muted()),
            };
            frame.render_widget(Paragraph::new(line), inner);
            return;
        };
        let mut header = vec![query_line(found.target.search_query().as_ref())];
        header.extend(
            found
                .failures
                .iter()
                .map(|failure| Line::from(failure.clone().warning())),
        );
        let header_height = u16::try_from(header.len()).unwrap_or(u16::MAX);
        let [top, body] =
            Layout::vertical([Constraint::Length(header_height), Constraint::Fill(1)]).areas(inner);
        frame.render_widget(Paragraph::new(header), top);
        if found.ranked.is_empty() {
            let text = if found.target.search_query().is_none() {
                "Nothing to search: the book has no ISBN, title or series."
            } else {
                "No candidates found."
            };
            frame.render_widget(Paragraph::new(Line::from(text.bold())), body);
            return;
        }
        let [list, detail] =
            Layout::horizontal([Constraint::Fill(2), Constraint::Fill(3)]).areas(body);
        render_list(frame, list, panel, hits);
        render_detail(frame, detail, panel);
    }

    pub(super) fn render_fetch_many(frame: &mut Frame, area: Rect, count: usize, hits: &Hits) {
        let width = area.width.saturating_sub(4).min(80);
        let inner = open_popup(frame, popup(area, width, 6), " Fetch metadata ");
        let text = vec![
            Line::from(format!(
                "Fetch metadata online for {count} {}?",
                plural(count, "book")
            )),
            Line::from(
                "Only certain matches are applied: same ISBN, or title and authors.".muted(),
            ),
            Line::from("Locked fields are kept; the others may be replaced.".muted()),
            key_hints(FETCH_MANY_KEYS),
        ];
        hits.hints(line(inner, text.len() - 1), FETCH_MANY_KEYS);
        frame.render_widget(Paragraph::new(text), inner);
    }
}

/// What was searched.
fn query_line(query: Option<&SearchQuery>) -> Line<'static> {
    let text = match query {
        Some(SearchQuery::Isbn(isbn)) => format!("Searched ISBN {isbn}"),
        Some(SearchQuery::Text {
            title,
            author: Some(author),
        }) => format!("Searched “{title}” by {author}"),
        Some(SearchQuery::Text {
            title,
            author: None,
        }) => format!("Searched “{title}”"),
        None => "Nothing searched".to_owned(),
    };
    Line::from(text.muted())
}

/// The candidates, best first, the highlighted one kept in view.
fn render_list(frame: &mut Frame, area: Rect, panel: &FetchPanel, hits: &Hits) {
    let ranked = panel.ranked();
    let selected = panel.selected;
    let certain = panel.found.as_ref().is_some_and(|found| found.certain);
    let block = Block::bordered()
        .title(format!(" {} {} ", ranked.len(), plural(ranked.len(), "candidate")).bold());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let rows = usize::from(inner.height.max(1));
    let first = selected.saturating_sub(rows - 1);
    hits.rows(inner, first, ranked.len(), Target::Row);
    let lines: Vec<Line<'_>> = ranked
        .iter()
        .enumerate()
        .skip(first)
        .take(rows)
        .map(|(index, scored)| {
            let metadata = &scored.candidate.metadata;
            let percent = format!("{:>3}% ", (scored.score.total * 100.0).round());
            let mark = if certain && index == 0 { "✓" } else { " " };
            let mut spans = vec![
                Span::from(if index == selected { "▌" } else { " " }),
                mark.success(),
                percent.accent(),
                Span::from(name(metadata).to_owned()),
            ];
            if let Some(year) = metadata.year {
                spans.push(format!(" ({year})").muted());
            }
            spans.push(format!("  {}", provider_name(scored.candidate.provider)).muted());
            let line = Line::from(spans);
            if index == selected {
                line.style(theme().selection)
            } else {
                line
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

/// The title of a candidate, else its series.
fn name(metadata: &BookMetadata) -> &str {
    metadata
        .title
        .as_deref()
        .or(metadata.series.as_deref())
        .unwrap_or("Untitled")
}

/// Cover, score and the resulting metadata of the highlighted candidate.
fn render_detail(frame: &mut Frame, area: Rect, panel: &FetchPanel) {
    let (Some(scored), Some((merged, changed))) = (panel.current(), panel.preview()) else {
        return;
    };
    let provider = provider_name(scored.candidate.provider);
    let block = Block::bordered().title(format!(" {provider} ").bold());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [cover, text] =
        Layout::horizontal([Constraint::Length(COVER.0 + 1), Constraint::Fill(1)]).areas(inner);
    let cover = Rect {
        width: COVER.0.min(cover.width),
        height: COVER.1.min(cover.height),
        ..cover
    };
    match panel.covers.get(&panel.selected) {
        Some(CoverState::Drawn(picture)) => frame.render_widget(Image::new(&picture.0), cover),
        Some(CoverState::Drawing) => {
            frame.render_widget(Paragraph::new("Drawing…".muted()).centered(), cover);
        }
        _ => frame.render_widget(Paragraph::new("No cover".muted()).centered(), cover),
    }
    let locked = panel
        .found
        .as_ref()
        .map_or(FieldSet::EMPTY, |found| found.locked);
    let mut lines = vec![score_line(scored), Line::default()];
    let cover = panel.added_cover().map(|candidate| candidate.provider);
    lines.extend(field_lines(&merged, changed, locked, cover));
    if changed.is_empty() && cover.is_none() {
        lines.push(Line::default());
        lines.push(Line::from("Nothing to change.".muted()));
    }
    if let Some(synopsis) = &merged.synopsis {
        lines.push(Line::default());
        lines.extend(synopsis_lines(synopsis));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), text);
}

/// The score and what it rests on.
fn score_line(scored: &Scored) -> Line<'static> {
    let score = &scored.score;
    let percent = |value: f32| format!("{}%", (value * 100.0).round());
    let mut reasons = vec![format!("title {}", percent(score.title))];
    if let Some(authors) = score.authors {
        reasons.push(format!("authors {}", percent(authors)));
    }
    if let Some(year) = score.year {
        reasons.push(format!("year {}", percent(year)));
    }
    match score.isbn {
        Some(true) => reasons.push("same ISBN".to_owned()),
        Some(false) => reasons.push("other ISBN".to_owned()),
        None => {}
    }
    if score.volume == Some(false) {
        reasons.push("other volume".to_owned());
    }
    Line::from(vec![
        format!("Score {} ", percent(score.total)).accent(),
        format!("({})", reasons.join(", ")).muted(),
    ])
}

/// One line per field of the result: changed fields marked, locked ones
/// noted; the provider of the cover added (the book has none), if any.
fn field_lines(
    metadata: &BookMetadata,
    changed: FieldSet,
    locked: FieldSet,
    cover: Option<&str>,
) -> Vec<Line<'static>> {
    let series = metadata
        .series
        .as_ref()
        .map(|series| match metadata.series_index {
            Some(index) => format!("{series} #{index}"),
            None => series.clone(),
        });
    let fields = [
        (FieldSet::TITLE, "Title", metadata.title.clone()),
        (
            FieldSet::AUTHORS,
            "Authors",
            (!metadata.authors.is_empty()).then(|| metadata.authors.join(", ")),
        ),
        (FieldSet::SERIES, "Series", series),
        (FieldSet::PUBLISHER, "Publisher", metadata.publisher.clone()),
        (
            FieldSet::YEAR,
            "Year",
            metadata.year.map(|year| year.to_string()),
        ),
        (
            FieldSet::ISBN,
            "ISBN",
            metadata.isbn.as_ref().map(ToString::to_string),
        ),
        (FieldSet::LANGUAGE, "Language", metadata.language.clone()),
        (
            FieldSet::TAGS,
            "Tags",
            (!metadata.tags.is_empty()).then(|| metadata.tags.join(", ")),
        ),
    ];
    let mut lines: Vec<Line<'static>> = fields
        .into_iter()
        .filter_map(|(field, label, value)| {
            let value = value?;
            let mut spans = vec![format!("{label:<10}").muted()];
            if changed.contains(field) {
                spans.push(value.accent());
                spans.push(" •".accent());
            } else {
                spans.push(Span::from(value));
            }
            if locked.contains(field) {
                spans.push(" (locked)".muted());
            }
            Some(Line::from(spans))
        })
        .collect();
    if changed.contains(FieldSet::SYNOPSIS) {
        lines.push(Line::from(vec![
            format!("{:<10}", "Synopsis").muted(),
            "new •".accent(),
        ]));
    }
    if let Some(provider) = cover {
        lines.push(Line::from(vec![
            format!("{:<10}", "Cover").muted(),
            format!("from {} •", provider_name(provider)).accent(),
        ]));
    }
    lines.push(Line::from("• changes on apply".muted()));
    lines
}
