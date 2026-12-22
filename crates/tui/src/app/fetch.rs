//! Fetch metadata (`f`): the candidates of the online providers for the
//! selected book, best first, with the cover of the highlighted one and
//! what applying it changes (its cover too when the book has none; `c`
//! takes the cover alone); or, on the marked books, certain matches
//! applied in the background.

use std::collections::HashMap;

use exlibrust_core::{
    BookId, BookMetadata, Candidate, FieldSet,
    library::merge_incoming,
    matching::{Scored, combine, cover_source},
};
use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::{App, Mode, display_title, plural};
use crate::worker::{Candidates, FetchCounts, Picture, Request, Response};

/// Size of the cover of the highlighted candidate (columns, rows).
pub(super) const COVER: (u16, u16) = (24, 12);

/// State of the candidate picker.
#[derive(Debug)]
pub(super) struct FetchPanel {
    pub(super) id: BookId,
    /// Title of the book, for the panel's title.
    pub(super) title: String,
    /// `None` while the providers are asked.
    pub(super) found: Option<Box<Candidates>>,
    /// Why the search could not run.
    pub(super) failed: Option<String>,
    /// Highlighted candidate.
    pub(super) selected: usize,
    /// Covers asked for, by position in the ranking.
    pub(super) covers: HashMap<usize, CoverState>,
}

/// A candidate's cover.
#[derive(Debug)]
pub(super) enum CoverState {
    /// Asked for, not answered yet.
    Drawing,
    /// Ready to draw.
    Drawn(Picture),
    /// None, or it cannot be drawn.
    Missing,
}

impl FetchPanel {
    fn new(id: BookId, title: String) -> Self {
        Self {
            id,
            title,
            found: None,
            failed: None,
            selected: 0,
            covers: HashMap::new(),
        }
    }

    /// The candidates, empty while searching.
    pub(super) fn ranked(&self) -> &[Scored] {
        self.found.as_ref().map_or(&[], |found| &found.ranked)
    }

    /// The highlighted candidate.
    pub(super) fn current(&self) -> Option<&Scored> {
        self.ranked().get(self.selected)
    }

    /// What applying the highlighted candidate makes of the book, and the
    /// fields it changes (locked ones are kept).
    pub(super) fn preview(&self) -> Option<(BookMetadata, FieldSet)> {
        let found = self.found.as_ref()?;
        let chosen = found.ranked.get(self.selected)?;
        let incoming = combine(&found.target, &found.ranked, chosen);
        Some(merge_incoming(
            &found.target.metadata,
            &incoming,
            found.locked,
        ))
    }

    /// The candidate whose cover applying the highlighted one adds: only
    /// when the book has no cover ([`cover_source`]).
    pub(super) fn added_cover(&self) -> Option<&Candidate> {
        let found = self.found.as_ref().filter(|found| !found.has_cover)?;
        let chosen = found.ranked.get(self.selected)?;
        cover_source(&found.target, &found.ranked, chosen)
    }

    /// The request applying the highlighted candidate (with its cover when
    /// the book has none), `None` when it would change nothing.
    fn apply(&self) -> Option<Request> {
        let found = self.found.as_ref()?;
        let chosen = found.ranked.get(self.selected)?;
        let metadata = combine(&found.target, &found.ranked, chosen);
        let (_, changed) = merge_incoming(&found.target.metadata, &metadata, found.locked);
        let cover = self.added_cover().cloned().map(Box::new);
        (!changed.is_empty() || cover.is_some()).then(|| Request::ApplyMatch {
            id: self.id,
            metadata: Box::new(metadata),
            cover,
        })
    }

    /// The request making the highlighted candidate's cover the book's,
    /// `None` when it has none.
    fn use_cover(&self) -> Option<Request> {
        let candidate = &self.current()?.candidate;
        candidate.cover_url.as_ref()?;
        Some(Request::ApplyCover {
            id: self.id,
            candidate: Box::new(candidate.clone()),
        })
    }

    /// Asks for the cover of the highlighted candidate once.
    fn cover_request(&mut self) -> Option<Request> {
        let candidate = &self.current()?.candidate;
        if self.covers.contains_key(&self.selected) {
            return None;
        }
        if candidate.cover_url.is_none() {
            self.covers.insert(self.selected, CoverState::Missing);
            return None;
        }
        let request = Request::CandidateCover {
            id: self.id,
            index: self.selected,
            candidate: Box::new(candidate.clone()),
            size: COVER,
        };
        self.covers.insert(self.selected, CoverState::Drawing);
        Some(request)
    }

    fn select(&mut self, index: usize) -> Option<Request> {
        let count = self.ranked().len();
        if count == 0 {
            return None;
        }
        self.selected = index.min(count - 1);
        self.cover_request()
    }
}

impl App {
    /// `f`: the picker for the selected book, or a confirmation to fill the
    /// marked books.
    pub(super) fn open_fetch(&mut self) {
        if self.fetching.is_some() {
            self.error("Metadata is being fetched (progress in the status bar)");
            return;
        }
        if !self.marked.is_empty() {
            self.mode = Mode::ConfirmFetchMany {
                ids: self.marked_ids(),
            };
            return;
        }
        let Some(book) = self.selected_book() else {
            self.error("No book selected");
            return;
        };
        let panel = FetchPanel::new(book.id, display_title(book).to_owned());
        self.requests.push(Request::FetchMetadata(book.id));
        self.status = None;
        self.mode = Mode::Fetch(Box::new(panel));
    }

    pub(super) fn on_fetch_key(&mut self, mut panel: Box<FetchPanel>, key: KeyEvent) {
        let count = panel.ranked().len();
        let request = match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return,
            KeyCode::Char('j') | KeyCode::Down => panel.select(panel.selected + 1),
            KeyCode::Char('k') | KeyCode::Up => panel.select(panel.selected.saturating_sub(1)),
            KeyCode::Char('g') | KeyCode::Home => panel.select(0),
            KeyCode::Char('G') | KeyCode::End => panel.select(count.saturating_sub(1)),
            KeyCode::Char('r') if panel.found.is_some() || panel.failed.is_some() => {
                *panel = FetchPanel::new(panel.id, std::mem::take(&mut panel.title));
                Some(Request::FetchMetadata(panel.id))
            }
            KeyCode::Enter | KeyCode::Char('y') => match panel.apply() {
                Some(request) => {
                    self.info("Applying the match…");
                    self.requests.push(request);
                    return;
                }
                None if panel.current().is_some() => {
                    self.info("Nothing to change: the book already has these values");
                    None
                }
                None => None,
            },
            KeyCode::Char('c') => match panel.use_cover() {
                Some(request) => {
                    self.info("Applying the cover…");
                    Some(request)
                }
                None if panel.current().is_some() => {
                    self.info("This candidate has no cover");
                    None
                }
                None => None,
            },
            _ => None,
        };
        self.requests.extend(request);
        self.mode = Mode::Fetch(panel);
    }

    /// A click on candidate `index` highlights it; a double click applies
    /// it, as Enter.
    pub(super) fn on_fetch_click(&mut self, index: usize, double: bool) {
        let Mode::Fetch(panel) = &mut self.mode else {
            return;
        };
        if index >= panel.ranked().len() {
            return;
        }
        let request = panel.select(index);
        self.requests.extend(request);
        if double {
            self.on_key_event(KeyEvent::from(KeyCode::Enter));
        }
    }

    pub(super) fn on_confirm_fetch_many_key(&mut self, ids: Vec<BookId>, key: KeyEvent) {
        match key.code {
            KeyCode::Char('y') | KeyCode::Enter => {
                self.status = None;
                self.fetching = Some((0, ids.len()));
                self.requests.push(Request::FetchMany(ids));
            }
            KeyCode::Char('n') | KeyCode::Esc => {}
            _ => self.mode = Mode::ConfirmFetchMany { ids },
        }
    }

    /// Updates the state for an answer about online metadata.
    pub(super) fn on_fetch_response(&mut self, response: Response) {
        match response {
            Response::Candidates(found) => {
                if let Mode::Fetch(panel) = &mut self.mode
                    && panel.id == found.id
                    && panel.found.is_none()
                {
                    panel.found = Some(found);
                    let request = panel.select(0);
                    self.requests.extend(request);
                }
            }
            Response::FetchFailed { id, message } => {
                if let Mode::Fetch(panel) = &mut self.mode
                    && panel.id == id
                {
                    panel.failed = Some(message.clone());
                }
                self.error(&format!("Cannot fetch metadata: {message}"));
            }
            Response::CandidateCover { id, index, picture } => {
                if let Mode::Fetch(panel) = &mut self.mode
                    && panel.id == id
                    && panel.found.is_some()
                {
                    let state = picture.map_or(CoverState::Missing, CoverState::Drawn);
                    panel.covers.insert(index, state);
                }
            }
            Response::MatchApplied { id, changed, cover } => {
                let count = changed.bits().count_ones();
                let fields = format!("Metadata updated ({count} {})", plural_fields(count));
                match cover {
                    None => self.info(&fields),
                    Some(Ok(())) if count == 0 => self.info("Cover added"),
                    Some(Ok(())) => self.info(&format!("{fields}, cover added")),
                    Some(Err(message)) if count == 0 => {
                        self.error(&format!("Cannot add the cover: {message}"));
                    }
                    Some(Err(message)) => {
                        self.error(&format!("{fields}; cannot add the cover: {message}"));
                    }
                }
                self.reload();
                if self.selected_id() == Some(id) {
                    self.requests.push(Request::Book(id));
                }
                if matches!(self.mode, Mode::Fetch(_)) {
                    self.mode = Mode::Browse;
                }
            }
            Response::CoverApplied { id } => {
                self.info("Cover updated");
                if let Mode::Fetch(panel) = &mut self.mode
                    && panel.id == id
                    && let Some(found) = &mut panel.found
                {
                    found.has_cover = true;
                }
                if self.selected_id() == Some(id) {
                    self.requests.push(Request::Book(id));
                }
            }
            Response::FetchProgress { done, total } => {
                if self.fetching.is_some() {
                    self.fetching = Some((done, total));
                }
            }
            Response::FetchedMany(counts) => {
                self.fetching = None;
                let text = fetched_text(&counts);
                if counts.failed > 0 {
                    self.error(&text);
                } else {
                    self.info(&text);
                }
                if !counts.updated.is_empty() {
                    self.reload();
                    if let Some(id) = self.selected_id()
                        && counts.updated.contains(&id)
                    {
                        self.requests.push(Request::Book(id));
                    }
                    self.offer_write_many(counts.updated);
                }
            }
            _ => {}
        }
    }

    /// Progress of the background fetch, for the status line.
    pub(super) fn fetch_status(&self) -> Option<String> {
        let (done, total) = self.fetching?;
        Some(format!("Fetching metadata {done}/{total} "))
    }
}

fn plural_fields(count: u32) -> &'static str {
    if count == 1 { "field" } else { "fields" }
}

/// Summary of a background fetch.
fn fetched_text(counts: &FetchCounts) -> String {
    let updated = counts.updated.len();
    let mut parts = vec![format!("Updated {updated} {}", plural(updated, "book"))];
    if counts.covers > 0 {
        parts.push(format!(
            "{} {} added",
            counts.covers,
            plural(counts.covers, "cover")
        ));
    }
    if counts.unchanged > 0 {
        parts.push(format!("{} already up to date", counts.unchanged));
    }
    if counts.unsure > 0 {
        parts.push(format!(
            "{} without a certain match (press f on each to choose)",
            counts.unsure
        ));
    }
    if counts.failed > 0 {
        parts.push(format!("{} failed (see the log)", counts.failed));
    }
    parts.join(", ")
}
