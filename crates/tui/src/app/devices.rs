//! E-reader popups: the send dialog (`p`: choose a reader and the options,
//! the images to keep with `i`, see the size estimate and the free space)
//! and the device panel (`P`: books on each reader, delete them). Rendering
//! is in `devices_view`.

use exlibrust_core::{
    BookId, Device, DeviceCopy, ImageChoice, SendOptions, SendOutcome, SendProgress, SendStage,
    SizeEstimate,
};

use super::{
    App, Mode, display_title,
    send_images::{CHECKBOX_COLUMNS, ImageList},
    view::human_size,
};
use crate::{
    mouse::Click,
    worker::{Request, Response},
};

/// Sizes and whether the device already has this version, or why the book
/// cannot be sent there.
type Estimate = Result<(SizeEstimate, bool), String>;

/// Detected readers and the chosen one.
#[derive(Debug, Default)]
pub(super) struct Devices {
    /// `None` while looking.
    pub(super) list: Option<Vec<Device>>,
    pub(super) selected: usize,
}

impl Devices {
    pub(super) fn current(&self) -> Option<&Device> {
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

    /// Chooses reader `index`; `true` if the choice changed.
    fn select(&mut self, index: usize) -> bool {
        let count = self.list.as_ref().map_or(0, Vec::len);
        let changed = index < count && index != self.selected;
        if changed {
            self.selected = index;
        }
        changed
    }

    fn boxed(&self) -> Option<Box<Device>> {
        self.current().cloned().map(Box::new)
    }
}

/// The send dialog.
#[derive(Debug)]
pub(super) struct SendDialog {
    pub(super) id: BookId,
    pub(super) title: String,
    pub(super) devices: Devices,
    pub(super) options: SendOptions,
    /// Bytes free on the chosen reader, with the estimate.
    pub(super) free: Option<u64>,
    /// `None` while estimating (or without a device).
    pub(super) estimate: Option<Estimate>,
    /// The book's images and their checklist.
    pub(super) images: ImageList,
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
    pub(super) devices: Devices,
    /// Books on the chosen reader; `None` while loading.
    pub(super) copies: Option<Vec<DeviceCopy>>,
    pub(super) selected: usize,
    /// Bytes free on the chosen reader, with its books.
    pub(super) free: Option<u64>,
    /// Title of the book being deleted, for the status line.
    pub(super) removing: Option<String>,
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
            free: None,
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

    /// A click on row `index` of the send dialog: a reader (a double click
    /// sends, as Enter), or an image of the checklist (on its checkbox, or
    /// a double click, keeps or drops it).
    pub(super) fn on_send_click(&mut self, index: usize, click: &Click) {
        let Mode::Send(dialog) = &mut self.mode else {
            return;
        };
        let dialog = &mut **dialog;
        if dialog.images.is_open() {
            let toggle = click.double || click.column < CHECKBOX_COLUMNS;
            let outcome = dialog
                .images
                .click(index, toggle, &mut dialog.options.images, dialog.id);
            self.requests.extend(outcome.requests);
            if outcome.changed {
                self.requests.extend(estimate_request(dialog));
            }
            return;
        }
        if dialog.devices.select(index) {
            self.requests.extend(estimate_request(dialog));
        }
        if click.double && dialog.devices.selected == index {
            self.on_key_event(super::KeyEvent::from(super::KeyCode::Enter));
        }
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
                free,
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
                    dialog.free = free;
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
            Response::DeviceBooks {
                device,
                copies,
                free,
            } => {
                if let Mode::Devices(panel) = &mut self.mode
                    && panel
                        .devices
                        .current()
                        .is_some_and(|current| current.key == device)
                {
                    panel.selected = panel.selected.min(copies.len().saturating_sub(1));
                    panel.copies = Some(copies);
                    panel.free = free;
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
}

/// Forgets the estimate and asks for the one of the chosen reader.
fn estimate_request(dialog: &mut SendDialog) -> Option<Request> {
    dialog.estimate = None;
    dialog.free = None;
    Some(Request::Estimate {
        id: dialog.id,
        device: dialog.devices.boxed()?,
        options: dialog.options.clone(),
    })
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
