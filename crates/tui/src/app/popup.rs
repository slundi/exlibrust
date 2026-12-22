//! Popups drawn over the main screen: import dialog, edit forms, remove
//! and write-back confirmations, rename preview, send dialog, device panel
//! and key help.

use exlibrust_core::LibraryMode;
use ratatui::{
    Frame,
    layout::{Constraint, Flex, Layout, Rect},
    style::Stylize,
    text::Line,
    widgets::{Block, Clear, Paragraph},
};

use super::{
    App, Mode,
    view::{CONFIRM_KEYS, WRITE_KEYS, help_text, key_hints, render_input},
};
use crate::{
    keymap::{LIBRARY_HELP, help_lines},
    theme::Themed,
};

/// Completion candidates shown in the import dialog.
const MAX_CANDIDATES: usize = 8;

impl App {
    /// Draws the popup of the current mode, if any, centred in `area`.
    pub(super) fn render_popup(&self, frame: &mut Frame, area: Rect) {
        let width = area.width.saturating_sub(4);
        match &self.mode {
            Mode::Browse | Mode::Search(_) | Mode::Reader(_) => {}
            Mode::Import { input, candidates } => {
                let shown = candidates.len().min(MAX_CANDIDATES);
                let more = usize::from(candidates.len() > MAX_CANDIDATES);
                let managed = self.library_mode == LibraryMode::Managed;
                let storage = usize::from(managed);
                let height = u16::try_from(3 + storage + shown + more).unwrap_or(u16::MAX);
                let rect = popup(area, width.min(72), height);
                let inner = open_popup(frame, rect, " Import a file or folder ");
                let [line, files, list] = Layout::vertical([
                    Constraint::Length(1),
                    Constraint::Length(u16::from(managed)),
                    Constraint::Fill(1),
                ])
                .areas(inner);
                render_input(frame, "> ", input, line);
                if managed {
                    let destination = if self.import_in_place {
                        "left where they are"
                    } else {
                        "copied into the library"
                    };
                    let text = Line::from(vec!["Files: ".muted(), destination.bold()]);
                    frame.render_widget(Paragraph::new(text), files);
                }
                let mut lines: Vec<Line<'_>> = candidates
                    .iter()
                    .take(MAX_CANDIDATES)
                    .map(|name| Line::from(name.as_str().muted()))
                    .collect();
                if more == 1 {
                    lines.push(Line::from(
                        format!("… {} more", candidates.len() - MAX_CANDIDATES).muted(),
                    ));
                }
                frame.render_widget(Paragraph::new(lines), list);
            }
            Mode::Send(dialog) => Self::render_send(frame, area, dialog),
            Mode::Devices(panel) => Self::render_devices(frame, area, panel),
            Mode::Edit(form) => form.render(frame, popup(area, width.min(80), form.height())),
            Mode::BulkEdit(form) => form.render(frame, popup(area, width.min(90), form.height())),
            Mode::ConfirmWriteMany { ids } => Self::render_write_many(frame, area, ids.len()),
            Mode::Rename(dialog) => Self::render_rename(frame, area, dialog),
            Mode::Duplicates(panel) => Self::render_duplicates(frame, area, panel),
            Mode::Fetch(panel) => Self::render_fetch(frame, area, panel),
            Mode::ConfirmFetchMany { ids } => Self::render_fetch_many(frame, area, ids.len()),
            Mode::ConfirmRemove { title, .. } => {
                let inner = open_popup(frame, popup(area, width.min(64), 4), " Remove ");
                let text = vec![
                    Line::from(format!("Remove “{title}” from the library?")),
                    key_hints(CONFIRM_KEYS),
                ];
                frame.render_widget(Paragraph::new(text), inner);
            }
            Mode::ConfirmWrite {
                title,
                path,
                managed,
                ..
            } => {
                let width = width.min(80);
                let height = if *managed { 5 } else { 6 };
                let inner = open_popup(frame, popup(area, width, height), " Write metadata ");
                let path = path.display().to_string();
                let mut text = vec![
                    Line::from(format!(
                        "Write the library metadata of “{title}” into its EPUB file?"
                    )),
                    Line::from(tail(&path, usize::from(inner.width)).muted()),
                ];
                if !*managed {
                    text.push(Line::from(
                        "This changes your original file (it is outside the library).".warning(),
                    ));
                }
                text.push(key_hints(WRITE_KEYS));
                frame.render_widget(Paragraph::new(text), inner);
            }
            Mode::Help => {
                let keys = help_lines(&self.keymap.library, LIBRARY_HELP);
                let height = u16::try_from(keys.len() + 2).unwrap_or(u16::MAX);
                let inner = open_popup(frame, popup(area, width.min(76), height), " Keys ");
                frame.render_widget(Paragraph::new(help_text(&keys)), inner);
            }
        }
    }
}

/// The end of `text` in at most `width` characters (`…` marks the cut).
pub(super) fn tail(text: &str, width: usize) -> String {
    let count = text.chars().count();
    if count <= width {
        return text.to_owned();
    }
    let kept: String = text.chars().skip(count + 1 - width.max(1)).collect();
    format!("…{kept}")
}

/// Clears `rect`, draws a titled border and returns the inner area.
pub(crate) fn open_popup(frame: &mut Frame, rect: Rect, title: &'static str) -> Rect {
    let block = Block::bordered().title(title.bold().accent());
    let inner = block.inner(rect);
    frame.render_widget(Clear, rect);
    frame.render_widget(block, rect);
    inner
}

/// A `width` × `height` rectangle centred in `area` (clamped to it).
pub(crate) fn popup(area: Rect, width: u16, height: u16) -> Rect {
    let [row] = Layout::vertical([Constraint::Length(height.min(area.height))])
        .flex(Flex::Center)
        .areas(area);
    let [rect] = Layout::horizontal([Constraint::Length(width.min(area.width))])
        .flex(Flex::Center)
        .areas(row);
    rect
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tail_keeps_the_end() {
        assert_eq!(tail("/books/dune.epub", 40), "/books/dune.epub");
        assert_eq!(tail("/books/dune.epub", 10), "…dune.epub");
        assert_eq!(tail("abc", 0), "…");
    }

    #[test]
    fn test_popup_is_centred_and_clamped() {
        let area = Rect::new(0, 0, 100, 20);
        assert_eq!(popup(area, 40, 10), Rect::new(30, 5, 40, 10));
        assert_eq!(
            popup(Rect::new(0, 0, 10, 4), 40, 10),
            Rect::new(0, 0, 10, 4)
        );
    }
}
