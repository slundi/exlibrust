//! Links in the EPUB reader: clicks on the text, the list of links on
//! screen, and the popup that follows, opens or copies one; back from a
//! followed link.

use exlibrust_core::{LinkTarget, resolve_link};
use ratatui::{
    crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind},
    layout::{Constraint, Flex, Layout, Position as Cell, Rect},
};

use super::{
    Overlay,
    epub::{EpubReader, Shown, Target},
    move_in_list,
};
use crate::{app::popup::popup, keymap::EpubAction, worker::Request};

/// Places kept for going back from followed links.
const BACK_DEPTH: usize = 32;
/// Widest link popup.
const POPUP_WIDTH: u16 = 64;
/// Rows of the link popup above its choices: text, destination, blank.
const POPUP_HEADER: u16 = 3;

/// A link picked on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LinkChoice {
    /// Text shown.
    pub(super) text: String,
    /// Target as written in the chapter.
    pub(super) href: String,
    /// Where it leads.
    pub(super) target: LinkTarget,
}

/// What the link popup offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LinkAction {
    /// Go to a place in the book.
    Follow,
    /// Open in the browser (or the mail client).
    Open,
    /// Copy the link text (links inside the book).
    CopyText,
    /// Copy the address.
    CopyAddress,
}

impl LinkAction {
    /// Text of the choice.
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Follow => "Go to the link",
            Self::Open => "Open in the browser",
            Self::CopyText => "Copy the text",
            Self::CopyAddress => "Copy the address",
        }
    }

    /// Shortcut key in the popup.
    pub(super) fn key(self) -> char {
        match self {
            Self::Follow | Self::Open => 'o',
            Self::CopyText | Self::CopyAddress => 'c',
        }
    }
}

impl LinkChoice {
    /// Choices of the popup.
    pub(super) fn actions(&self) -> &'static [LinkAction] {
        match self.target {
            LinkTarget::Chapter { .. } => &[LinkAction::Follow, LinkAction::CopyText],
            LinkTarget::Web(_) => &[LinkAction::Open, LinkAction::CopyAddress],
            LinkTarget::Other => &[LinkAction::CopyAddress],
        }
    }
}

/// Screen areas of the EPUB reader.
#[derive(Debug, Clone, Copy)]
pub(super) struct Areas {
    pub(super) title: Rect,
    /// Between the title and status lines; popups open over it.
    pub(super) body: Rect,
    pub(super) status: Rect,
    /// The text column, centred in the body.
    pub(super) column: Rect,
}

/// The link popup for `choice` in `body`.
pub(super) fn link_popup_area(body: Rect, choice: &LinkChoice) -> Rect {
    let choices = u16::try_from(choice.actions().len()).unwrap_or(1);
    // Borders, header, choices, key hints.
    let height = 2 + POPUP_HEADER + choices + 1;
    popup(body, body.width.saturating_sub(4).min(POPUP_WIDTH), height)
}

/// Row of the first choice in a link popup at `rect` (inside its border).
fn first_choice_row(rect: Rect) -> u16 {
    rect.y + 1 + POPUP_HEADER
}

impl EpubReader {
    /// Title line, body, status line and text column in `area`.
    pub(super) fn areas(&self, area: Rect) -> Areas {
        let [title, body, status] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(1),
        ])
        .areas(area);
        let [column] = Layout::horizontal([Constraint::Length(self.geometry().width)])
            .flex(Flex::Center)
            .areas(body);
        Areas {
            title,
            body,
            status,
            column,
        }
    }

    fn screen_areas(&self) -> Areas {
        let (columns, rows) = self.common.screen;
        self.areas(Rect::new(0, 0, columns, rows))
    }

    /// Link `link` of the chapter on screen, with its destination.
    fn choice(&self, link: usize) -> Option<LinkChoice> {
        let link = self.loaded.as_ref()?.layout.links.get(link)?;
        Some(LinkChoice {
            text: link.text.clone(),
            href: link.href.clone(),
            target: resolve_link(&self.chapters, self.chapter, &link.href),
        })
    }

    /// Links with a cell on screen, in reading order.
    pub(super) fn screen_links(&self) -> Vec<usize> {
        let mut links: Vec<usize> = Vec::new();
        for shown in self.shown() {
            if let Shown::Row(_, row) = shown {
                for span in &row.links {
                    if !links.contains(&span.link) {
                        links.push(span.link);
                    }
                }
            }
        }
        links
    }

    /// The links action: the popup of the only link on screen, or a list.
    pub(super) fn show_links(&mut self) {
        let mut choices: Vec<LinkChoice> = self
            .screen_links()
            .into_iter()
            .filter_map(|link| self.choice(link))
            .collect();
        match choices.len() {
            0 => self.common.error("No links on this screen"),
            1 => self.open_popup(choices.remove(0)),
            _ => {
                self.common.overlay = Overlay::Links {
                    links: choices,
                    selected: 0,
                };
            }
        }
    }

    fn open_popup(&mut self, choice: LinkChoice) {
        self.common.overlay = Overlay::Link {
            choice,
            selected: 0,
        };
    }

    /// Mouse: a click on a link opens its popup, a click on a choice of the
    /// popup runs it (elsewhere closes it), the wheel scrolls.
    pub(super) fn on_mouse(&mut self, mouse: MouseEvent) {
        let reading = matches!(self.common.overlay, Overlay::None);
        match mouse.kind {
            MouseEventKind::ScrollDown if reading => self.scroll_down(),
            MouseEventKind::ScrollUp if reading => self.scroll_up(),
            MouseEventKind::Down(MouseButton::Left) => self.on_click(mouse.column, mouse.row),
            _ => {}
        }
    }

    fn on_click(&mut self, x: u16, y: u16) {
        let areas = self.screen_areas();
        match std::mem::take(&mut self.common.overlay) {
            Overlay::None => {
                if let Some(choice) = self.link_under(areas.column, x, y) {
                    self.open_popup(choice);
                }
            }
            Overlay::Link { choice, selected } => {
                let rect = link_popup_area(areas.body, &choice);
                if !rect.contains(Cell { x, y }) {
                    return;
                }
                let action = y
                    .checked_sub(first_choice_row(rect))
                    .and_then(|index| choice.actions().get(usize::from(index)))
                    .copied();
                match action {
                    Some(action) => self.run(&choice, action),
                    None => self.common.overlay = Overlay::Link { choice, selected },
                }
            }
            // Other popups are used with keys.
            other => self.common.overlay = other,
        }
    }

    /// The link drawn at screen cell (`x`, `y`), if any.
    fn link_under(&self, column: Rect, x: u16, y: u16) -> Option<LinkChoice> {
        if !column.contains(Cell { x, y }) {
            return None;
        }
        let Shown::Row(row, _) = *self.shown().get(usize::from(y - column.y))? else {
            return None;
        };
        let link = self.loaded.as_ref()?.layout.link_at(row, x - column.x)?;
        self.choice(link)
    }

    /// Keys of the list of links on screen.
    pub(super) fn on_links_key(&mut self, links: Vec<LinkChoice>, selected: usize, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q' | 'f') => {}
            KeyCode::Enter => {
                if let Some(choice) = links.get(selected) {
                    self.open_popup(choice.clone());
                }
            }
            code => {
                let selected = move_in_list(selected, links.len(), code);
                self.common.overlay = Overlay::Links { links, selected };
            }
        }
    }

    /// Keys of the link popup.
    pub(super) fn on_link_key(&mut self, choice: LinkChoice, selected: usize, key: KeyEvent) {
        let actions = choice.actions();
        let action = match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return,
            KeyCode::Enter => actions.get(selected).copied(),
            KeyCode::Char(letter) => actions
                .iter()
                .copied()
                .find(|action| action.key() == letter || (letter == 'y' && action.key() == 'c')),
            _ => None,
        };
        match action {
            Some(action) => self.run(&choice, action),
            None => {
                let selected = move_in_list(selected, actions.len(), key.code);
                self.common.overlay = Overlay::Link { choice, selected };
            }
        }
    }

    fn run(&mut self, choice: &LinkChoice, action: LinkAction) {
        match (action, &choice.target) {
            (LinkAction::Follow, LinkTarget::Chapter { index, fragment }) => {
                self.follow(*index, fragment.clone());
            }
            (LinkAction::Open, LinkTarget::Web(url)) => {
                self.common.info(format!("Opening {url}"));
                self.common.requests.push(Request::OpenUrl(url.clone()));
            }
            (LinkAction::CopyText, _) if !choice.text.is_empty() => {
                self.copy(choice.text.clone());
            }
            _ => self.copy(choice.href.clone()),
        }
    }

    fn copy(&mut self, text: String) {
        self.common.info(format!("Copied “{text}”"));
        self.common.requests.push(Request::Copy(text));
    }

    /// Goes to a place of the book, remembering this one.
    fn follow(&mut self, chapter: usize, fragment: Option<String>) {
        let block = self
            .loaded
            .as_ref()
            .map_or(0, |loaded| loaded.layout.block_of_row(self.top));
        if self.back.len() == BACK_DEPTH {
            self.back.remove(0);
        }
        self.back.push((self.chapter, block));
        match self.common.keymap.epub.first(EpubAction::Back) {
            Some(key) => self.common.info(format!("{key} comes back here")),
            None => self.common.status = None,
        }
        self.go_to(chapter, fragment.map_or(Target::Start, Target::Anchor));
    }

    /// Back to where the last followed link was.
    pub(super) fn back(&mut self) {
        match self.back.pop() {
            Some((chapter, block)) => {
                self.common.status = None;
                self.go_to(chapter, Target::Top(block));
            }
            None => self.common.error("No link followed yet"),
        }
    }
}
