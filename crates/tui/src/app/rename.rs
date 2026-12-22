//! Rename preview (`R`): the moves the file name pattern makes for the
//! marked or selected books, the folder that files outside the library go
//! to, then the rename.

use std::{cell::Cell, mem, path::Path};

use exlibrust_core::{FileRename, config::expand_home};
use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent},
    layout::{Constraint, Layout, Rect},
    text::Line,
    widgets::Paragraph,
};

use super::{
    App, Mode, plural,
    popup::{open_popup, popup, tail},
    view::{key_hints, render_input},
};
use crate::{
    completion,
    input::Input,
    mouse::{Hits, Target},
    theme::Themed,
    worker::{RenamePlan, Request},
};

/// Rows of the rename dialog around the list: pattern, folder lines, blank,
/// count, key hints, borders.
const RENAME_CHROME: u16 = 8;

/// Rename preview: the moves the pattern makes, and the folder that files
/// outside the library go to.
#[derive(Debug)]
pub(super) struct RenameDialog {
    pub(super) plan: RenamePlan,
    /// Library folder, stripped from the paths shown.
    root: String,
    /// Folder for files outside the library (shown when there are some).
    folder: Input,
    /// Folder text the shown plan was made with.
    planned: String,
    /// Folder text of the plan asked for.
    requested: String,
    /// Completion candidates of the folder input.
    candidates: Vec<String>,
    /// First move shown.
    offset: usize,
    /// Moves that fit, measured at render time.
    visible: Cell<usize>,
    /// A new plan was asked for.
    pending: bool,
}

impl RenameDialog {
    /// A click on the folder input, drawn `width` columns wide, at `column`.
    pub(super) fn click_folder(&mut self, width: u16, column: u16) {
        self.folder.click(width, column);
    }

    fn new(plan: RenamePlan, root: String) -> Self {
        let planned = plan
            .folder
            .as_ref()
            .map(|folder| folder.display().to_string())
            .unwrap_or_default();
        Self {
            plan,
            root,
            folder: Input::new(planned.clone()),
            planned,
            requested: String::new(),
            candidates: Vec::new(),
            offset: 0,
            visible: Cell::new(1),
            pending: false,
        }
    }

    /// The plan asked for failed: the folder can be changed and tried again.
    pub(super) fn failed(&mut self) {
        self.pending = false;
        self.requested.clear();
    }

    /// The folder typed differs from the one of the plan shown.
    fn folder_changed(&self) -> bool {
        self.folder.value().trim() != self.planned
    }

    fn scroll(&mut self, delta: isize) {
        let last = self
            .plan
            .renames
            .len()
            .saturating_sub(self.visible.get().max(1));
        self.offset = self.offset.saturating_add_signed(delta).min(last);
    }

    /// `path` relative to the library when inside it.
    fn shown(&self, path: &Path) -> String {
        path.strip_prefix(&self.root).map_or_else(
            |_| path.display().to_string(),
            |relative| relative.display().to_string(),
        )
    }

    /// Key hints of the dialog.
    pub(super) fn keys(&self) -> Vec<(String, &'static str)> {
        let mut keys = Vec::new();
        if self.folder_changed() {
            keys.push(("Enter".to_owned(), "preview"));
        } else if !self.plan.renames.is_empty() {
            keys.push(("Enter".to_owned(), "rename"));
        }
        if self.plan.referenced > 0 {
            keys.push(("Tab".to_owned(), "complete"));
        }
        keys.push(("↑↓".to_owned(), "scroll"));
        keys.push(("Esc".to_owned(), "cancel"));
        keys
    }
}

impl App {
    /// Asks for the moves a rename would make, to preview them.
    pub(super) fn plan_rename(&mut self) {
        let ids = self.targets();
        if ids.is_empty() {
            self.error("No book selected");
            return;
        }
        self.info("Preparing the rename…");
        self.requests
            .push(Request::PlanRenames { ids, folder: None });
    }

    pub(super) fn on_rename_key(&mut self, mut dialog: Box<RenameDialog>, key: KeyEvent) {
        let page = isize::try_from(dialog.visible.get().max(1)).unwrap_or(1);
        match key.code {
            KeyCode::Esc => return,
            KeyCode::Down => dialog.scroll(1),
            KeyCode::Up => dialog.scroll(-1),
            KeyCode::PageDown => dialog.scroll(page),
            KeyCode::PageUp => dialog.scroll(-page),
            KeyCode::Enter if dialog.pending => {}
            KeyCode::Enter if dialog.folder_changed() => {
                let text = dialog.folder.value().trim();
                let folder = (!text.is_empty()).then(|| expand_home(text));
                dialog.requested = text.to_owned();
                dialog.pending = true;
                self.requests.push(Request::PlanRenames {
                    ids: dialog.plan.ids.clone(),
                    folder,
                });
            }
            KeyCode::Enter if dialog.plan.renames.is_empty() => {
                self.error("Every file already follows the pattern");
            }
            KeyCode::Enter => {
                let count = dialog.plan.renames.len();
                self.info(&format!("Renaming {count} {}…", plural(count, "file")));
                self.requests.push(Request::Rename {
                    ids: dialog.plan.ids,
                    folder: dialog.plan.folder,
                });
                return;
            }
            KeyCode::Tab if dialog.plan.referenced > 0 => {
                let completion = completion::complete(dialog.folder.value());
                dialog.folder.set(completion.value);
                dialog.candidates = completion.candidates;
            }
            // Typing goes to the folder input, shown for referenced files.
            _ if dialog.plan.referenced > 0 && dialog.folder.on_key(key) => {
                dialog.candidates.clear();
            }
            _ => {}
        }
        self.mode = Mode::Rename(dialog);
    }

    /// Shows a rename plan: in the open dialog if it is for the same books,
    /// else in a new one (unless there is nothing to show).
    pub(super) fn on_rename_plan(&mut self, plan: RenamePlan) {
        if let Mode::Rename(dialog) = &mut self.mode
            && dialog.plan.ids == plan.ids
        {
            // The text typed, not the folder (`~` is expanded).
            dialog.planned = mem::take(&mut dialog.requested);
            dialog.plan = plan;
            dialog.offset = 0;
            dialog.pending = false;
            return;
        }
        if !matches!(self.mode, Mode::Browse) {
            return;
        }
        if plan.renames.is_empty() && plan.referenced == 0 {
            self.info("Every file already follows the pattern");
            return;
        }
        self.status = None;
        self.mode = Mode::Rename(Box::new(RenameDialog::new(plan, self.library.clone())));
    }

    pub(super) fn render_rename(frame: &mut Frame, area: Rect, dialog: &RenameDialog, hits: &Hits) {
        let renames = &dialog.plan.renames;
        let wanted = u16::try_from(renames.len().max(1) * 2)
            .unwrap_or(u16::MAX)
            .saturating_add(RENAME_CHROME);
        let width = area.width.saturating_sub(4).min(110);
        let inner = open_popup(frame, popup(area, width, wanted), " Rename files ");
        let referenced = dialog.plan.referenced;
        let folder_rows = if referenced > 0 { 3 } else { 0 };
        let [pattern, note, input, candidates, list, count, keys] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(folder_rows.min(1)),
            Constraint::Length(folder_rows.min(1)),
            Constraint::Length(folder_rows.min(1)),
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(inner);
        let line = Line::from(vec!["Pattern ".muted(), dialog.plan.pattern.clone().into()]);
        frame.render_widget(Paragraph::new(line), pattern);
        if referenced > 0 {
            let text = format!(
                "{referenced} {} outside the library: move them under this folder (empty: leave them)",
                plural(referenced, "file")
            );
            frame.render_widget(Paragraph::new(text.muted()), note);
            let text = render_input(frame, "> ", &dialog.folder, input);
            hits.add(text, Target::Input);
            let names = dialog.candidates.join("  ");
            frame.render_widget(Paragraph::new(names.muted()), candidates);
        }

        let width = usize::from(list.width.saturating_sub(2));
        let visible = usize::from(list.height / 2).max(1);
        dialog.visible.set(visible);
        let mut lines: Vec<Line<'_>> = Vec::new();
        for rename in renames.iter().skip(dialog.offset).take(visible) {
            lines.extend(rename_lines(dialog, rename, width));
        }
        if renames.is_empty() {
            lines.push(Line::from(
                "Every file already follows the pattern.".muted(),
            ));
        }
        frame.render_widget(Paragraph::new(lines), list);

        let status = if dialog.pending {
            "Preparing the preview…".to_owned()
        } else if dialog.folder_changed() {
            "Enter shows the moves into the new folder".to_owned()
        } else {
            let shown = dialog.offset + visible.min(renames.len().saturating_sub(dialog.offset));
            format!(
                "{} {} to rename{}",
                renames.len(),
                plural(renames.len(), "file"),
                if renames.len() > visible {
                    format!(" ({}–{shown} shown)", dialog.offset + 1)
                } else {
                    String::new()
                }
            )
        };
        frame.render_widget(Paragraph::new(status.accent()), count);
        let hints = dialog.keys();
        frame.render_widget(Paragraph::new(key_hints(&hints)), keys);
        hits.hints(keys, &hints);
    }
}

/// The two lines of a move: old path, then the new one.
fn rename_lines(dialog: &RenameDialog, rename: &FileRename, width: usize) -> [Line<'static>; 2] {
    [
        Line::from(tail(&dialog.shown(&rename.from), width + 2).muted()),
        Line::from(vec![
            "→ ".accent(),
            tail(&dialog.shown(&rename.to), width).into(),
        ]),
    ]
}
