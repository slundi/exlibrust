//! E-reader popups: the send dialog (`p`: choose a reader and the options,
//! the images to keep with `i`, see the size estimate) and the device panel
//! (`P`: books on each reader, delete them).

use exlibrust_core::{
    BookId, Device, DeviceCopy, ImageChoice, SendOptions, SendOutcome, SendProgress, SendStage,
    SizeEstimate,
};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Stylize,
    text::{Line, Span},
    widgets::Paragraph,
};

use super::{
    App, Mode, display_title,
    popup::{open_popup, popup},
    send_images::ImageList,
    view::human_size,
};
use crate::{
    theme::{Themed, theme},
    worker::{Request, Response},
};

/// Sizes and whether the device already has this version, or why the book
/// cannot be sent there.
type Estimate = Result<(SizeEstimate, bool), String>;

/// Detected readers and the chosen one.
#[derive(Debug, Default)]
pub(super) struct Devices {
    /// `None` while looking.
    list: Option<Vec<Device>>,
    selected: usize,
}

impl Devices {
    fn current(&self) -> Option<&Device> {
        self.list.as_ref()?.get(self.selected)
    }

    /// Replaces the list, keeping the chosen reader when it is still there.
    fn set(&mut self, list: Vec<Device>) {
        let key = self.current().map(|device| device.key.clone());
        self.selected = key
            .and_then(|key| list.iter().position(|device| device.key == key))
            .unwrap_or(0);
        self.list = Some(list);
    }

    /// Moves the choice by `delta` (wrapping); `true` if it changed.
    fn step(&mut self, delta: isize) -> bool {
        let count = self.list.as_ref().map_or(0, Vec::len);
        if count < 2 {
            return false;
        }
        let count = isize::try_from(count).unwrap_or(isize::MAX);
        let current = isize::try_from(self.selected).unwrap_or(0);
        self.selected = usize::try_from((current + delta).rem_euclid(count)).unwrap_or(0);
        true
    }

    fn boxed(&self) -> Option<Box<Device>> {
        self.current().cloned().map(Box::new)
    }
}

/// The send dialog.
#[derive(Debug)]
pub(super) struct SendDialog {
    id: BookId,
    title: String,
    devices: Devices,
    options: SendOptions,
    /// `None` while estimating (or without a device).
    estimate: Option<Estimate>,
    /// The book's images and their checklist.
    images: ImageList,
}

impl SendDialog {
    /// Whether the image checklist has the keyboard.
    pub(super) fn choosing_images(&self) -> bool {
        self.images.is_open()
    }
}

/// The device panel.
#[derive(Debug, Default)]
pub(super) struct DevicePanel {
    devices: Devices,
    /// Books on the chosen reader; `None` while loading.
    copies: Option<Vec<DeviceCopy>>,
    selected: usize,
    /// Title of the book being deleted, for the status line.
    removing: Option<String>,
}

impl App {
    /// `p`: send the selected book.
    pub(super) fn open_send_dialog(&mut self) {
        if self.sending.is_some() {
            self.error("A send is already running");
            return;
        }
        let Some(book) = self.selected_book() else {
            self.error("No book selected");
            return;
        };
        self.mode = Mode::Send(Box::new(SendDialog {
            id: book.id,
            title: display_title(book).to_owned(),
            devices: Devices::default(),
            options: SendOptions::default(),
            estimate: None,
            images: ImageList::default(),
        }));
        self.requests.push(Request::Devices);
    }

    /// `P`: books on the readers.
    pub(super) fn open_device_panel(&mut self) {
        self.mode = Mode::Devices(Box::default());
        self.requests.push(Request::Devices);
    }

    pub(super) fn on_send_key(&mut self, mut dialog: Box<SendDialog>, key: super::KeyEvent) {
        use super::KeyCode;
        if dialog.images.is_open() {
            let outcome = dialog
                .images
                .on_key(key, &mut dialog.options.images, dialog.id);
            self.requests.extend(outcome.requests);
            if outcome.changed {
                self.requests.extend(estimate_request(&mut dialog));
            }
            self.mode = Mode::Send(dialog);
            return;
        }
        let mut estimate = false;
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return,
            KeyCode::Char('j') | KeyCode::Down | KeyCode::Tab => estimate = dialog.devices.step(1),
            KeyCode::Char('k') | KeyCode::Up | KeyCode::BackTab => {
                estimate = dialog.devices.step(-1);
            }
            KeyCode::Char('o') => {
                dialog.options.optimise = !dialog.options.optimise;
                estimate = true;
            }
            KeyCode::Char('x') => {
                dialog.options.images = if dialog.options.images == ImageChoice::CoverOnly {
                    ImageChoice::All
                } else {
                    ImageChoice::CoverOnly
                };
                estimate = true;
            }
            KeyCode::Char('i') => match dialog.images.open(dialog.id) {
                Ok(requests) => self.requests.extend(requests),
                Err(message) => self.error(message),
            },
            KeyCode::Char('f') => dialog.options.force = !dialog.options.force,
            KeyCode::Char('r') => {
                dialog.devices.list = None;
                dialog.estimate = None;
                self.requests.push(Request::Devices);
            }
            KeyCode::Enter => match (dialog.devices.boxed(), &dialog.estimate) {
                (None, _) => self.error("No e-reader to send to"),
                (Some(_), Some(Err(message))) => {
                    let message = message.clone();
                    self.error(&message);
                }
                (Some(device), _) => {
                    self.info(&format!("Sending {} to {}…", dialog.title, device.label));
                    self.sending = Some(SendProgress {
                        stage: SendStage::Preparing,
                        done: 0,
                        total: 0,
                    });
                    self.requests.push(Request::Send {
                        id: dialog.id,
                        title: dialog.title,
                        device,
                        options: dialog.options,
                    });
                    return;
                }
            },
            _ => {}
        }
        if estimate {
            self.requests.extend(estimate_request(&mut dialog));
        }
        self.mode = Mode::Send(dialog);
    }

    pub(super) fn on_devices_key(&mut self, mut panel: Box<DevicePanel>, key: super::KeyEvent) {
        use super::KeyCode;
        let count = panel.copies.as_ref().map_or(0, Vec::len);
        let mut reload = false;
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return,
            KeyCode::Tab | KeyCode::Char('l') | KeyCode::Right => reload = panel.devices.step(1),
            KeyCode::BackTab | KeyCode::Char('h') | KeyCode::Left => {
                reload = panel.devices.step(-1);
            }
            KeyCode::Char('j') | KeyCode::Down => {
                panel.selected = (panel.selected + 1).min(count.saturating_sub(1));
            }
            KeyCode::Char('k') | KeyCode::Up => panel.selected = panel.selected.saturating_sub(1),
            KeyCode::Char('r') => {
                panel.devices.list = None;
                panel.copies = None;
                self.requests.push(Request::Devices);
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                let copy = panel
                    .copies
                    .as_ref()
                    .and_then(|copies| copies.get(panel.selected));
                if let (Some(copy), Some(device)) = (copy, panel.devices.boxed()) {
                    let title = copy.title.clone().unwrap_or_else(|| "Untitled".to_owned());
                    self.info(&format!("Deleting {title} from {}…", device.label));
                    self.requests.push(Request::RemoveFromDevice {
                        id: copy.book_id,
                        device,
                    });
                    panel.removing = Some(title);
                }
            }
            _ => {}
        }
        if reload {
            panel.copies = None;
            panel.selected = 0;
            if let Some(device) = panel.devices.boxed() {
                self.requests.push(Request::DeviceBooks(device));
            }
        }
        self.mode = Mode::Devices(panel);
    }

    /// Handles the answers to device requests.
    pub(super) fn on_device_response(&mut self, response: Response) {
        match response {
            Response::Devices(list) => match &mut self.mode {
                Mode::Send(dialog) => {
                    dialog.devices.set(list);
                    self.requests.extend(estimate_request(dialog));
                }
                Mode::Devices(panel) => {
                    panel.devices.set(list);
                    panel.copies = None;
                    if let Some(device) = panel.devices.boxed() {
                        self.requests.push(Request::DeviceBooks(device));
                    }
                }
                _ => {}
            },
            Response::Estimate {
                id,
                device,
                options,
                estimate,
            } => {
                if let Mode::Send(dialog) = &mut self.mode
                    && dialog.id == id
                    && dialog
                        .devices
                        .current()
                        .is_some_and(|current| current.key == device)
                    && dialog.options.optimise == options.optimise
                    && dialog.options.images == options.images
                {
                    dialog.estimate = Some(estimate);
                }
            }
            Response::BookImages { id, images } => {
                if let Mode::Send(dialog) = &mut self.mode
                    && dialog.id == id
                {
                    let (requests, problem) = dialog.images.set_images(id, images);
                    self.requests.extend(requests);
                    if let Some(problem) = problem {
                        self.error(&problem);
                    }
                }
            }
            Response::ImageThumbnail { id, name, picture } => {
                if let Mode::Send(dialog) = &mut self.mode
                    && dialog.id == id
                {
                    dialog.images.set_thumbnail(name, picture);
                }
            }
            Response::SendProgress(progress) => {
                if self.sending.is_some() {
                    self.sending = Some(progress);
                }
            }
            Response::Sent {
                title,
                device,
                outcome,
            } => {
                self.sending = None;
                self.info(&describe(&title, &device, &outcome));
            }
            Response::SendFailed(message) => {
                self.sending = None;
                self.error(&message);
            }
            Response::DeviceBooks { device, copies } => {
                if let Mode::Devices(panel) = &mut self.mode
                    && panel
                        .devices
                        .current()
                        .is_some_and(|current| current.key == device)
                {
                    panel.selected = panel.selected.min(copies.len().saturating_sub(1));
                    panel.copies = Some(copies);
                    if let Some(title) = panel.removing.take() {
                        self.info(&format!("Deleted {title} from the e-reader"));
                    }
                }
            }
            _ => {}
        }
    }

    /// Send progress for the status line.
    pub(super) fn send_status(&self) -> Option<String> {
        let progress = self.sending?;
        Some(match progress.stage {
            SendStage::Preparing if progress.total == 0 => "Sending: preparing… ".to_owned(),
            SendStage::Preparing => {
                format!("Sending: preparing {}/{} ", progress.done, progress.total)
            }
            SendStage::Copying => format!(
                "Sending: copying {}% ",
                progress.done.saturating_mul(100) / progress.total.max(1)
            ),
        })
    }

    pub(super) fn render_send(frame: &mut Frame, area: Rect, dialog: &SendDialog) {
        if dialog.images.is_open() {
            dialog.images.render(
                frame,
                area,
                &dialog.title,
                &dialog.options.images,
                estimate_line(dialog),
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
        lines.extend(device_lines(&dialog.devices));
        lines.push(Line::default());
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

    pub(super) fn render_devices(frame: &mut Frame, area: Rect, panel: &DevicePanel) {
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

/// Forgets the estimate and asks for the one of the chosen reader.
fn estimate_request(dialog: &mut SendDialog) -> Option<Request> {
    dialog.estimate = None;
    Some(Request::Estimate {
        id: dialog.id,
        device: dialog.devices.boxed()?,
        options: dialog.options.clone(),
    })
}

/// The size estimate, or why the book cannot be sent.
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
            if *present && !dialog.options.force {
                spans.push(" · already on the e-reader".warning());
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

/// A finished send in a sentence.
fn describe(title: &str, device: &str, outcome: &SendOutcome) -> String {
    match outcome {
        SendOutcome::Sent { size, .. } => {
            format!("Sent {title} to {device} ({})", human_size(*size))
        }
        SendOutcome::Unchanged { .. } => format!("{title} is already on {device}"),
    }
}
