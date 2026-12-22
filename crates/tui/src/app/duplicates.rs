//! Duplicates panel (`D`): groups found by the scan, the copy to keep
//! (recommended one preselected), merge, keep both or dismiss.

use exlibrust_core::{BookId, DuplicateGroup, MergeOthers, MergePlan, RemoveFiles};
use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::{App, Mode, plural};
use crate::worker::{Request, Response, ScanStage};

/// One group in the panel and the choices made on it.
#[derive(Debug)]
pub(super) struct Entry {
    pub(super) group: DuplicateGroup,
    /// Copy to keep (0: the recommended one).
    pub(super) keep: usize,
    /// Copy under the cursor.
    pub(super) cursor: usize,
}

impl Entry {
    fn ids(&self) -> Vec<BookId> {
        self.group.copies.iter().map(|copy| copy.book.id).collect()
    }

    fn contains(&self, id: BookId) -> bool {
        self.group.copies.iter().any(|copy| copy.book.id == id)
    }

    /// The kept book and the others, best quality first.
    fn merge(&self) -> Option<(BookId, Vec<BookId>)> {
        let keep = self.group.copies.get(self.keep)?.book.id;
        let others = self.ids().into_iter().filter(|id| *id != keep).collect();
        Some((keep, others))
    }
}

/// State of the duplicates panel.
#[derive(Debug, Default)]
pub(super) struct DuplicatePanel {
    /// `None` while scanning.
    pub(super) entries: Option<Vec<Entry>>,
    pub(super) selected: usize,
    /// Merge plan waiting for confirmation.
    pub(super) confirm: Option<Box<MergePlan>>,
    /// Why the last scan failed.
    pub(super) failed: Option<String>,
    /// Library folder, stripped from the paths shown.
    pub(super) root: String,
}

impl DuplicatePanel {
    fn set(&mut self, groups: Vec<DuplicateGroup>) {
        self.entries = Some(
            groups
                .into_iter()
                .map(|group| Entry {
                    group,
                    keep: 0,
                    cursor: 0,
                })
                .collect(),
        );
        self.selected = 0;
        self.failed = None;
    }

    pub(super) fn current(&self) -> Option<&Entry> {
        self.entries.as_ref()?.get(self.selected)
    }

    fn current_mut(&mut self) -> Option<&mut Entry> {
        self.entries.as_mut()?.get_mut(self.selected)
    }

    /// Drops the group holding `id`; `true` if there was one.
    fn forget(&mut self, id: BookId) -> bool {
        let Some(entries) = &mut self.entries else {
            return false;
        };
        let before = entries.len();
        entries.retain(|entry| !entry.contains(id));
        self.selected = self.selected.min(entries.len().saturating_sub(1));
        entries.len() < before
    }

    /// The groups left, for the next opening of the panel.
    fn into_groups(self) -> Option<Vec<DuplicateGroup>> {
        self.entries
            .map(|entries| entries.into_iter().map(|entry| entry.group).collect())
    }
}

impl App {
    /// `D`: the groups of the last scan, or a new scan.
    pub(super) fn open_duplicates(&mut self) {
        let mut panel = DuplicatePanel {
            root: self.library.clone(),
            ..DuplicatePanel::default()
        };
        match self.found.take() {
            Some(groups) => panel.set(groups),
            None => self.start_scan(),
        }
        self.mode = Mode::Duplicates(Box::new(panel));
    }

    /// A click on group `index` shows its copies (not while a merge waits
    /// for confirmation).
    pub(super) fn on_group_click(&mut self, index: usize) {
        if let Mode::Duplicates(panel) = &mut self.mode
            && panel.confirm.is_none()
            && index < panel.entries.as_ref().map_or(0, Vec::len)
        {
            panel.selected = index;
        }
    }

    /// A click on copy `index` of the shown group puts the cursor on it; a
    /// double click keeps it, as Space.
    pub(super) fn on_copy_click(&mut self, index: usize, double: bool) {
        if let Mode::Duplicates(panel) = &mut self.mode
            && panel.confirm.is_none()
            && let Some(entry) = panel.current_mut()
            && index < entry.group.copies.len()
        {
            entry.cursor = index;
            if double {
                entry.keep = index;
            }
        }
    }

    fn start_scan(&mut self) {
        if self.scan.is_none() {
            self.scan = Some((ScanStage::Signatures, 0, 0));
            self.requests.push(Request::FindDuplicates);
        }
    }

    pub(super) fn on_duplicates_key(&mut self, mut panel: Box<DuplicatePanel>, key: KeyEvent) {
        if let Some(plan) = panel.confirm.take() {
            let action = match key.code {
                KeyCode::Char('y') | KeyCode::Enter => Some(MergeOthers::Remove(RemoveFiles::Keep)),
                KeyCode::Char('D') => Some(MergeOthers::Remove(RemoveFiles::Delete)),
                KeyCode::Char('a') => Some(MergeOthers::Attach),
                KeyCode::Char('n') | KeyCode::Esc => None,
                _ => {
                    panel.confirm = Some(plan);
                    self.mode = Mode::Duplicates(panel);
                    return;
                }
            };
            if let Some(action) = action {
                let count = plan.removed.len() + 1;
                self.info(&format!("Merging {count} {}…", plural(count, "book")));
                self.requests.push(Request::Merge {
                    keep: plan.keep,
                    others: plan.removed,
                    action,
                });
            }
            self.mode = Mode::Duplicates(panel);
            return;
        }
        let count = panel.entries.as_ref().map_or(0, Vec::len);
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                if let Some(groups) = panel.into_groups() {
                    self.found = Some(groups);
                }
                return;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                panel.selected = (panel.selected + 1).min(count.saturating_sub(1));
            }
            KeyCode::Char('k') | KeyCode::Up => panel.selected = panel.selected.saturating_sub(1),
            KeyCode::Tab | KeyCode::Char('l') | KeyCode::Right => step(&mut panel, 1),
            KeyCode::BackTab | KeyCode::Char('h') | KeyCode::Left => step(&mut panel, -1),
            KeyCode::Char(' ') | KeyCode::Enter => {
                if let Some(entry) = panel.current_mut() {
                    entry.keep = entry.cursor;
                }
            }
            KeyCode::Char('m') => {
                if let Some((keep, others)) = panel.current().and_then(Entry::merge) {
                    self.info("Preparing the merge…");
                    self.requests.push(Request::PlanMerge { keep, others });
                }
            }
            KeyCode::Char('s') => {
                if let Some(id) = panel
                    .current()
                    .and_then(|entry| entry.ids().first().copied())
                {
                    panel.forget(id);
                    self.info("Kept both: the group comes back at the next scan");
                }
            }
            KeyCode::Char('x') => {
                if let Some(ids) = panel.current().map(Entry::ids) {
                    self.info("Marking as not duplicates…");
                    self.requests.push(Request::DismissDuplicates(ids));
                }
            }
            KeyCode::Char('r') => {
                panel.entries = None;
                panel.failed = None;
                self.start_scan();
            }
            _ => {}
        }
        self.mode = Mode::Duplicates(panel);
    }

    /// Updates the state for an answer about duplicates.
    pub(super) fn on_duplicates_response(&mut self, response: Response) {
        match response {
            Response::ScanProgress { stage, done, total } => {
                if self.scan.is_some() {
                    self.scan = Some((stage, done, total));
                }
            }
            Response::Duplicates(groups) => {
                self.scan = None;
                match &mut self.mode {
                    Mode::Duplicates(panel) if panel.entries.is_none() => panel.set(groups),
                    _ => {
                        let text = match groups.len() {
                            0 => "No duplicates found".to_owned(),
                            count => format!(
                                "Found {count} {} of duplicates: press D to see them",
                                plural(count, "group")
                            ),
                        };
                        self.info(&text);
                        self.found = Some(groups);
                    }
                }
            }
            Response::ScanFailed(message) => {
                self.scan = None;
                if let Mode::Duplicates(panel) = &mut self.mode {
                    panel.failed = Some(message.clone());
                }
                self.error(&format!("Duplicate scan failed: {message}"));
            }
            Response::MergePlan(plan) => {
                if let Mode::Duplicates(panel) = &mut self.mode
                    && panel
                        .current()
                        .and_then(Entry::merge)
                        .is_some_and(|(keep, _)| keep == plan.keep)
                {
                    self.status = None;
                    panel.confirm = Some(plan);
                }
            }
            Response::Merged(plan) => {
                self.forget_group(plan.keep);
                for id in &plan.removed {
                    self.marked.remove(id);
                }
                let title = plan.metadata.title.as_deref().unwrap_or("Untitled");
                let count = plan.removed.len();
                self.info(&format!(
                    "Merged {count} {} into “{title}”",
                    plural(count, "book")
                ));
                self.reload();
                if self.selected_id() == Some(plan.keep) {
                    self.requests.push(Request::Book(plan.keep));
                }
            }
            Response::Dismissed(ids) => {
                if let Some(id) = ids.first() {
                    self.forget_group(*id);
                }
                self.info(&format!("{} books marked as not duplicates", ids.len()));
            }
            _ => {}
        }
    }

    /// Drops the group holding `id`, in the panel or the stored scan.
    fn forget_group(&mut self, id: BookId) {
        if let Mode::Duplicates(panel) = &mut self.mode
            && panel.forget(id)
        {
            return;
        }
        if let Some(groups) = &mut self.found {
            groups.retain(|group| group.copies.iter().all(|copy| copy.book.id != id));
        }
    }

    /// Scan progress for the status line.
    pub(super) fn scan_status(&self) -> Option<String> {
        let (stage, done, total) = self.scan?;
        Some(match stage {
            ScanStage::Signatures if total == 0 => "Duplicates: scanning… ".to_owned(),
            ScanStage::Signatures => format!("Duplicates: reading {done}/{total} "),
            ScanStage::Rating => format!("Duplicates: rating copies {done}/{total} "),
        })
    }
}

/// Moves the copy cursor of the current group by `delta`, wrapping.
fn step(panel: &mut DuplicatePanel, delta: isize) {
    if let Some(entry) = panel.current_mut() {
        let count = isize::try_from(entry.group.copies.len().max(1)).unwrap_or(1);
        let current = isize::try_from(entry.cursor).unwrap_or(0);
        entry.cursor = usize::try_from((current + delta).rem_euclid(count)).unwrap_or(0);
    }
}
