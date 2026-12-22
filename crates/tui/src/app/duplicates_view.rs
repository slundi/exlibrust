//! Rendering of the duplicates panel: the groups, the copies of the chosen
//! group with their quality reasons, the merge confirmation.

use std::path::Path;

use exlibrust_core::{
    BookFormat, Confidence, DuplicateCopy, DuplicateGroup, MergePlan, QualityReason,
};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Stylize,
    text::{Line, Span},
    widgets::{Block, Paragraph, Wrap},
};

use super::{
    App,
    duplicates::{DuplicatePanel, Entry},
    plural,
    popup::{line, lines_from, open_popup, popup, tail},
    view::{FIELD_NAMES, human_size, key_hints},
};
use crate::{
    mouse::{Hits, Target},
    theme::{Themed, theme},
};

/// Keys of the merge confirmation.
pub(super) const MERGE_KEYS: &[(&str, &str)] = &[
    ("y", "merge, keep their files"),
    ("D", "merge, delete their files"),
    ("a", "attach them as other formats"),
    ("n", "cancel"),
];
/// Keys of the panel.
pub(super) const DUPLICATE_KEYS: &[(&str, &str)] = &[
    ("j k", "group"),
    ("Tab", "copy"),
    ("Space", "keep this copy"),
    ("m", "merge"),
    ("s", "keep both"),
    ("x", "not duplicates"),
    ("r", "rescan"),
    ("Esc", "close"),
];

impl App {
    pub(super) fn render_duplicates(
        frame: &mut Frame,
        area: Rect,
        panel: &DuplicatePanel,
        hits: &Hits,
    ) {
        let rect = popup(
            area,
            area.width.saturating_sub(2),
            area.height.saturating_sub(1),
        );
        let inner = open_popup(frame, rect, " Duplicates ");
        let Some(entries) = &panel.entries else {
            let line = match &panel.failed {
                Some(message) => Line::from(format!("The scan failed: {message}").error()),
                None => Line::from("Looking for duplicates (progress in the status bar)…".muted()),
            };
            frame.render_widget(Paragraph::new(line), inner);
            return;
        };
        if entries.is_empty() {
            let lines = vec![
                Line::from("No duplicates left.".bold()),
                Line::from(
                    "Books dismissed as not duplicates never come back; r scans again.".muted(),
                ),
            ];
            frame.render_widget(Paragraph::new(lines), inner);
            return;
        }
        let [list, detail] =
            Layout::horizontal([Constraint::Fill(2), Constraint::Fill(3)]).areas(inner);
        render_groups(frame, list, entries, panel.selected, hits);
        if let Some(entry) = panel.current() {
            render_copies(frame, detail, entry, &panel.root, hits);
        }
        if let Some(plan) = &panel.confirm {
            render_confirm(frame, inner, plan, hits);
        }
    }
}

fn render_groups(frame: &mut Frame, area: Rect, entries: &[Entry], selected: usize, hits: &Hits) {
    let block = Block::bordered()
        .title(format!(" {} {} ", entries.len(), plural(entries.len(), "group")).bold());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let rows = usize::from(inner.height.max(1));
    let first = selected.saturating_sub(rows - 1);
    let width = usize::from(inner.width);
    hits.rows(inner, first, entries.len(), Target::Row);
    let lines: Vec<Line<'_>> = entries
        .iter()
        .enumerate()
        .skip(first)
        .take(rows)
        .map(|(index, entry)| {
            let group = &entry.group;
            let title = group
                .copies
                .first()
                .and_then(|copy| copy.book.metadata.title.as_deref())
                .unwrap_or("Untitled");
            let badge = format!("{:<9}", short_confidence(group.confidence));
            let count = format!(" ×{}", group.copies.len());
            let room = width.saturating_sub(badge.chars().count() + count.chars().count() + 1);
            let title: String = title.chars().take(room).collect();
            let line = Line::from(vec![
                Span::from(if index == selected { "▌" } else { " " }),
                confidence_span(group.confidence, badge),
                Span::from(title),
                count.muted(),
            ]);
            if index == selected {
                line.style(theme().selection)
            } else {
                line
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

fn render_copies(frame: &mut Frame, area: Rect, entry: &Entry, root: &str, hits: &Hits) {
    let block = Block::bordered().title(format!(" {} ", confidence_name(&entry.group)).bold());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let width = usize::from(inner.width);
    let blocks: Vec<Vec<Line<'static>>> = entry
        .group
        .copies
        .iter()
        .enumerate()
        .map(|(index, copy)| {
            copy_lines(
                copy,
                index == entry.keep,
                index == entry.cursor,
                root,
                width,
            )
        })
        .collect();
    // Scroll so the copy under the cursor fits.
    let height = usize::from(inner.height);
    let mut first = 0;
    while first < entry.cursor
        && blocks[first..=entry.cursor]
            .iter()
            .map(Vec::len)
            .sum::<usize>()
            > height
    {
        first += 1;
    }
    // Each copy takes several lines: a click on any of them is on the copy.
    let mut top = 0;
    for (index, block) in blocks.iter().enumerate().skip(first) {
        let size = u16::try_from(block.len()).unwrap_or(u16::MAX);
        let rows = lines_from(inner, top);
        hits.add(
            Rect {
                height: size.min(rows.height),
                ..rows
            },
            Target::Item(index),
        );
        top += block.len();
    }
    let lines: Vec<Line<'static>> = blocks.into_iter().skip(first).flatten().collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

/// A copy: whether it is kept, title, file, then its quality reasons.
fn copy_lines(
    copy: &DuplicateCopy,
    kept: bool,
    cursor: bool,
    root: &str,
    width: usize,
) -> Vec<Line<'static>> {
    let book = &copy.book;
    let metadata = &book.metadata;
    let mut header = vec![
        Span::from(if cursor { "▶ " } else { "  " }),
        if kept {
            "◉ keep ".success().bold()
        } else {
            "○      ".muted()
        },
        Span::from(
            metadata
                .title
                .clone()
                .unwrap_or_else(|| "Untitled".to_owned()),
        )
        .bold(),
    ];
    if !metadata.authors.is_empty() {
        header.push(format!(" — {}", metadata.authors.join(", ")).into());
    }
    header.push(format!("  score {}", copy.quality.score).accent());
    let header = Line::from(header);
    let mut lines = vec![if cursor {
        header.style(theme().selection)
    } else {
        header
    }];

    let mut facts = vec![format!("book {}", book.id)];
    if let Some(file) = book.files.first() {
        facts.push(file.format.extension().to_owned());
        facts.push(human_size(file.size));
    }
    if let Some(pages) = copy.pages {
        facts.push(format!("{pages} {}", plural(pages, "page")));
    }
    lines.push(Line::from(
        format!("         {}", facts.join(" · ")).muted(),
    ));
    for file in &book.files {
        let shown = Path::new(&file.path).strip_prefix(root).map_or_else(
            |_| file.path.display().to_string(),
            |relative| relative.display().to_string(),
        );
        lines.push(Line::from(
            format!("         {}", tail(&shown, width.saturating_sub(9))).muted(),
        ));
    }
    for reason in &copy.quality.reasons {
        let points = reason.points();
        let label = format!("{points:>+5}  ");
        lines.push(Line::from(vec![
            Span::from("    "),
            match points {
                0 => label.muted(),
                positive if positive > 0 => label.success(),
                _ => label.error(),
            },
            Span::from(reason_text(reason)),
        ]));
    }
    lines.push(Line::default());
    lines
}

fn render_confirm(frame: &mut Frame, area: Rect, plan: &MergePlan, hits: &Hits) {
    let mut lines = vec![Line::from(format!(
        "Merge {} {} into “{}”?",
        plan.removed.len(),
        plural(plan.removed.len(), "book"),
        plan.metadata.title.as_deref().unwrap_or("Untitled")
    ))];
    let filled: Vec<&str> = FIELD_NAMES
        .iter()
        .filter(|(field, _)| plan.filled.contains(*field))
        .map(|(_, name)| *name)
        .collect();
    let mut facts = Vec::new();
    if !filled.is_empty() {
        facts.push(format!("Filled from the others: {}", filled.join(", ")));
    }
    if let Some(from) = plan.progress_from {
        facts.push(format!("Reading position from book {from}"));
    }
    if plan.bookmarks > 0 {
        facts.push(format!(
            "{} {} moved over",
            plan.bookmarks,
            plural(plan.bookmarks, "bookmark")
        ));
    }
    if let Some(from) = plan.cover_from {
        facts.push(format!("Cover from book {from}"));
    }
    if !plan.devices.is_empty() {
        facts.push(format!("E-reader copies on {}", plan.devices.join(", ")));
    }
    if !plan.renamed.is_empty() {
        facts.push(format!(
            "{} {} renamed after the pattern",
            plan.renamed.len(),
            plural(plan.renamed.len(), "file")
        ));
    }
    if facts.is_empty() {
        facts.push("Nothing to carry over: the others are only removed".to_owned());
    }
    lines.extend(facts.into_iter().map(|fact| Line::from(fact.muted())));
    lines.push(Line::default());
    lines.push(key_hints(MERGE_KEYS));
    let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
    let inner = open_popup(
        frame,
        popup(area, area.width.saturating_sub(4).min(100), height),
        " Merge ",
    );
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
    // The key hints end the popup.
    hits.hints(
        line(inner, usize::from(inner.height.saturating_sub(1))),
        MERGE_KEYS,
    );
}

/// What a quality reason means, in a few words.
pub(crate) fn reason_text(reason: &QualityReason) -> String {
    match reason {
        QualityReason::Metadata { filled, locked } => {
            format!("{filled} of 9 metadata fields, {locked} edited")
        }
        QualityReason::Cover { width, height } => format!("cover {width}×{height}"),
        QualityReason::NoCover => "no cover".to_owned(),
        QualityReason::PageResolution { width, height } => format!("pages {width}×{height}"),
        QualityReason::Format {
            format,
            epub_version,
        } => match (format, epub_version) {
            (BookFormat::Epub, Some(version)) => format!("EPUB {version}"),
            (format, _) => format.extension().to_uppercase(),
        },
        QualityReason::TableOfContents { entries: 0 } => "no table of contents".to_owned(),
        QualityReason::TableOfContents { entries } => {
            format!(
                "table of contents ({entries} {})",
                plural(*entries, "entry")
            )
        }
        QualityReason::BrokenChapters { broken, total } => {
            format!("{broken} of {total} chapters broken")
        }
        QualityReason::MissingFile => "file missing".to_owned(),
        QualityReason::Unreadable { message } => format!("unreadable: {message}"),
        QualityReason::ReadingProgress { fraction } => {
            format!("read {:.0} %", fraction * 100.0)
        }
        QualityReason::Bookmarks { count } => format!("{count} {}", plural(*count, "bookmark")),
    }
}

fn short_confidence(confidence: Confidence) -> &'static str {
    match confidence {
        Confidence::ExactCopy => "exact",
        Confidence::SameContent => "content",
        Confidence::SameIsbn => "ISBN",
        Confidence::SameMetadata => "metadata",
        Confidence::Doubtful => "doubtful",
    }
}

fn confidence_span(confidence: Confidence, text: String) -> Span<'static> {
    match confidence {
        Confidence::ExactCopy | Confidence::SameContent => text.success(),
        Confidence::SameIsbn | Confidence::SameMetadata => text.accent(),
        Confidence::Doubtful => text.warning(),
    }
}

/// The confidence of a group in words.
pub(crate) fn confidence_name(group: &DuplicateGroup) -> String {
    match group.confidence {
        Confidence::ExactCopy => "Exact copies (same file)".to_owned(),
        Confidence::SameContent => match group.similarity {
            Some(similarity) => format!("Same content ({:.0} % in common)", similarity * 100.0),
            None => "Same content".to_owned(),
        },
        Confidence::SameIsbn => "Same ISBN".to_owned(),
        Confidence::SameMetadata => "Same title, author, volume and language".to_owned(),
        Confidence::Doubtful => "Doubtful: an ISBN shared by different volumes".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_reasons_are_described_in_words() {
        let cases = [
            (
                QualityReason::Metadata {
                    filled: 7,
                    locked: 2,
                },
                "7 of 9 metadata fields, 2 edited",
            ),
            (
                QualityReason::Cover {
                    width: 600,
                    height: 900,
                },
                "cover 600×900",
            ),
            (
                QualityReason::PageResolution {
                    width: 1600,
                    height: 2400,
                },
                "pages 1600×2400",
            ),
            (
                QualityReason::Format {
                    format: BookFormat::Cbz,
                    epub_version: None,
                },
                "CBZ",
            ),
            (
                QualityReason::Format {
                    format: BookFormat::Epub,
                    epub_version: None,
                },
                "EPUB",
            ),
            (
                QualityReason::TableOfContents { entries: 1 },
                "table of contents (1 entry)",
            ),
            (
                QualityReason::BrokenChapters {
                    broken: 2,
                    total: 30,
                },
                "2 of 30 chapters broken",
            ),
            (QualityReason::MissingFile, "file missing"),
            (
                QualityReason::Unreadable {
                    message: "bad zip".into(),
                },
                "unreadable: bad zip",
            ),
            (
                QualityReason::ReadingProgress { fraction: 0.456 },
                "read 46 %",
            ),
            (QualityReason::Bookmarks { count: 1 }, "1 bookmark"),
        ];
        for (reason, text) in cases {
            assert_eq!(reason_text(&reason), text);
        }
    }

    #[test]
    fn test_confidence_names() {
        let group = |confidence, similarity| DuplicateGroup {
            confidence,
            copies: Vec::new(),
            similarity,
        };
        assert_eq!(
            confidence_name(&group(Confidence::SameContent, None)),
            "Same content"
        );
        assert_eq!(
            confidence_name(&group(Confidence::SameIsbn, None)),
            "Same ISBN"
        );
        assert_eq!(short_confidence(Confidence::ExactCopy), "exact");
        assert_eq!(short_confidence(Confidence::SameIsbn), "ISBN");
        assert_eq!(short_confidence(Confidence::SameMetadata), "metadata");
    }
}
