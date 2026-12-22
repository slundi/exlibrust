//! Rendering of the e-reader popups: the send dialog (readers, options,
//! size estimate and free space) and the device panel (books on a reader).

use exlibrust_core::{DeviceCopy, ImageChoice, device::SPACE_MARGIN};
use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent},
    layout::{Constraint, Layout, Rect},
    style::Stylize,
    text::{Line, Span},
    widgets::Paragraph,
};

use super::{
    App,
    devices::{DevicePanel, Devices, SendDialog},
    popup::{line, lines_from, open_popup, popup},
    view::human_size,
};
use crate::{
    mouse::{Hits, Target},
    theme::{Themed, theme},
};

impl App {
    pub(super) fn render_send(frame: &mut Frame, area: Rect, dialog: &SendDialog, hits: &Hits) {
        if dialog.images.is_open() {
            dialog.images.render(
                frame,
                area,
                &dialog.title,
                &dialog.options.images,
                estimate_line(dialog),
                hits,
            );
            return;
        }
        let device_rows = dialog
            .devices
            .list
            .as_ref()
            .map_or(1, |list| list.len().max(2));
        let height = u16::try_from(device_rows + 11).unwrap_or(u16::MAX);
        let inner = open_popup(
            frame,
            popup(area, area.width.saturating_sub(4).min(72), height),
            " Send to an e-reader ",
        );
        let mut lines = vec![Line::from(dialog.title.clone().bold()), Line::default()];
        let readers = dialog.devices.list.as_ref().map_or(0, Vec::len);
        hits.rows(lines_from(inner, lines.len()), 0, readers, Target::Row);
        lines.extend(device_lines(&dialog.devices));
        lines.push(Line::default());
        // The option lines press their keys.
        for (index, key) in ['o', 'x', 'i', 'f'].into_iter().enumerate() {
            let target = Target::Key(KeyEvent::from(KeyCode::Char(key)));
            hits.add(line(inner, lines.len() + index), target);
        }
        let options = &dialog.options;
        lines.push(toggle(
            options.optimise,
            "o",
            "optimise images for the screen",
        ));
        lines.push(toggle(
            options.images == ImageChoice::CoverOnly,
            "x",
            "remove images (keep the cover)",
        ));
        lines.push(dialog.images.summary(&options.images));
        lines.push(toggle(options.force, "f", "send even if already there"));
        lines.push(Line::default());
        lines.push(estimate_line(dialog));
        frame.render_widget(Paragraph::new(lines), inner);
    }

    pub(super) fn render_devices(frame: &mut Frame, area: Rect, panel: &DevicePanel, hits: &Hits) {
        let rect = popup(
            area,
            area.width.saturating_sub(4).min(90),
            area.height.saturating_sub(2),
        );
        let inner = open_popup(frame, rect, " E-readers ");
        let [header, _, list] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(inner);
        let Some(device) = panel.devices.current() else {
            let lines = match &panel.devices.list {
                None => vec![Line::from("Looking for e-readers…".muted())],
                Some(_) => not_found(),
            };
            frame.render_widget(Paragraph::new(lines), inner);
            return;
        };
        let count = panel.devices.list.as_ref().map_or(0, Vec::len);
        let mut spans = vec![
            device.label.clone().bold().accent(),
            format!(" {} · {}", device.profile.name, device.root.display()).muted(),
        ];
        if let (Some(_), Some(free)) = (&panel.copies, panel.free) {
            spans.push(format!(" · {} free", human_size(free)).muted());
        }
        if count > 1 {
            spans.push(format!("  ({}/{count}, Tab: next)", panel.devices.selected + 1).muted());
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), header);
        let lines: Vec<Line<'_>> = match &panel.copies {
            None => vec![Line::from("Loading…".muted())],
            Some(copies) if copies.is_empty() => {
                vec![Line::from("No book sent from this library yet.".muted())]
            }
            Some(copies) => {
                let rows = usize::from(list.height.max(1));
                let first = panel.selected.saturating_sub(rows - 1);
                hits.rows(list, first, copies.len(), Target::Row);
                copies
                    .iter()
                    .enumerate()
                    .skip(first)
                    .take(rows)
                    .map(|(index, copy)| copy_line(copy, index == panel.selected))
                    .collect()
            }
        };
        frame.render_widget(Paragraph::new(lines), list);
    }
}

/// The size estimate and the free space, or why the book cannot be sent.
fn estimate_line(dialog: &SendDialog) -> Line<'static> {
    match (&dialog.estimate, dialog.devices.current()) {
        (_, None) => Line::default(),
        (None, Some(_)) => Line::from("Estimating the size…".muted()),
        (Some(Err(message)), Some(_)) => Line::from(message.clone().error()),
        (Some(Ok((estimate, present))), Some(_)) => {
            let mut spans = vec![Span::from(format!(
                "{} → about {}",
                human_size(estimate.original),
                human_size(estimate.estimated)
            ))];
            let copied = !*present || dialog.options.force;
            if !copied {
                spans.push(" · already on the e-reader".warning());
            }
            match dialog.free {
                // As the copy checks it, with the reader's margin.
                Some(free) if copied && estimate.estimated > free.saturating_sub(SPACE_MARGIN) => {
                    spans.push(format!(" · does not fit: {} free", human_size(free)).error());
                }
                Some(free) => spans.push(format!(" · {} free", human_size(free)).muted()),
                None => {}
            }
            Line::from(spans)
        }
    }
}

fn device_lines(devices: &Devices) -> Vec<Line<'static>> {
    let Some(list) = &devices.list else {
        return vec![Line::from("Looking for e-readers…".muted())];
    };
    if list.is_empty() {
        return not_found();
    }
    list.iter()
        .enumerate()
        .map(|(index, device)| {
            let marker = if index == devices.selected {
                "▌"
            } else {
                " "
            };
            let line = Line::from(vec![
                Span::from(format!("{marker}{} ", device.label)),
                format!("({}) {}", device.profile.name, device.root.display()).muted(),
            ]);
            if index == devices.selected {
                line.style(theme().selection)
            } else {
                line
            }
        })
        .collect()
}

fn not_found() -> Vec<Line<'static>> {
    vec![
        Line::from("No e-reader found.".warning()),
        Line::from("Plug one in (USB storage) and press r, or set a `path` in [devices].".muted()),
    ]
}

fn toggle(on: bool, key: &'static str, label: &'static str) -> Line<'static> {
    Line::from(vec![
        Span::from(if on { "[x] " } else { "[ ] " }),
        key.bold().accent(),
        format!(" {label}").into(),
    ])
}

fn copy_line(copy: &DeviceCopy, selected: bool) -> Line<'static> {
    let line = Line::from(vec![
        Span::from(format!(
            "{}{} ",
            if selected { "▌" } else { " " },
            copy.title.as_deref().unwrap_or("Untitled")
        )),
        format!("{} · {}", copy.path.display(), human_size(copy.size)).muted(),
    ]);
    if selected {
        line.style(theme().selection)
    } else {
        line
    }
}
