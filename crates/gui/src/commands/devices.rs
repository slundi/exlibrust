//! E-reader commands: detection, size estimates, the images of a book to
//! choose from, sends (progress over a [`Channel`]) and the books on a
//! device. Each runs on its own library connection (SQLite WAL), so a long
//! send never blocks browsing.

use std::path::PathBuf;

use anyhow::{Context, Result};
use exlibrust_core::{
    BookId, BookImage, Device, DeviceCopy, SendOptions, SendOutcome, SendProgress, SizeEstimate,
    device::detect,
};
use serde::Serialize;
use tauri::{State, ipc::Channel};

use crate::{
    error::CommandError,
    state::{AppState, blocking, reporter},
};

/// The size of a book once prepared for a device.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Estimate {
    /// Sizes before and after preparation, unless the book cannot be sent
    /// there (see `problem`).
    pub estimate: Option<SizeEstimate>,
    /// Why the book cannot be sent there (unsupported format…).
    pub problem: Option<String>,
    /// The device already has this version.
    pub on_device: bool,
    /// Free space on the device, in bytes.
    pub free: Option<u64>,
}

/// What a send did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Sent {
    /// The file on the device.
    pub path: PathBuf,
    /// Bytes written; `None` when the device already had this version.
    pub size: Option<u64>,
}

/// The books on a device.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeviceBooks {
    /// Free space, in bytes.
    pub free: Option<u64>,
    /// Copies sent from this library.
    pub copies: Vec<DeviceCopy>,
}

/// The estimate of sending book `id` to `device`, or why it cannot be sent.
pub fn estimate(
    state: &AppState,
    id: BookId,
    device: &Device,
    options: &SendOptions,
) -> Result<Estimate> {
    let library = state.connection()?;
    let limits = state.import.limits;
    let free = device.free_space();
    Ok(match library.estimate_send(id, device, options, limits) {
        Ok(estimate) => Estimate {
            estimate: Some(estimate),
            problem: None,
            on_device: library.is_on_device(id, device, options)?,
            free,
        },
        Err(error) => Estimate {
            estimate: None,
            problem: Some(error.to_string()),
            on_device: false,
            free,
        },
    })
}

/// Prepares and copies book `id` to `device`.
pub fn send(
    state: &AppState,
    id: BookId,
    device: &Device,
    options: &SendOptions,
    progress: &(dyn Fn(SendProgress) + Sync),
) -> Result<Sent> {
    let outcome = state
        .connection()?
        .send_to_device(id, device, options, state.import.limits, progress)
        .with_context(|| format!("cannot send the book to {}", device.label))?;
    log::info!("book {id} → {}: {outcome:?}", device.key);
    Ok(match outcome {
        SendOutcome::Sent { path, size } => Sent {
            path,
            size: Some(size),
        },
        SendOutcome::Unchanged { path } => Sent { path, size: None },
    })
}

/// Free space and the books sent to `device`.
pub fn books_on(state: &AppState, device: &Device) -> Result<DeviceBooks> {
    Ok(DeviceBooks {
        free: device.free_space(),
        copies: state.connection()?.device_copies(&device.key)?,
    })
}

/// Detected e-readers and fixed-path profiles.
#[tauri::command]
pub async fn devices(state: State<'_, AppState>) -> Result<Vec<Device>, CommandError> {
    let state = state.inner().clone();
    blocking(move || {
        let devices = detect(&state.profiles);
        log::info!(
            "devices found: {:?}",
            devices.iter().map(|device| &device.key).collect::<Vec<_>>()
        );
        Ok(devices)
    })
    .await
}

/// The size of a book once prepared for a device.
#[tauri::command]
pub async fn estimate_send(
    state: State<'_, AppState>,
    id: BookId,
    device: Device,
    options: SendOptions,
) -> Result<Estimate, CommandError> {
    let state = state.inner().clone();
    blocking(move || estimate(&state, id, &device, &options)).await
}

/// The images of an EPUB, to choose which ones a send keeps.
#[tauri::command]
pub async fn book_images(
    state: State<'_, AppState>,
    id: BookId,
) -> Result<Vec<BookImage>, CommandError> {
    let state = state.inner().clone();
    blocking(move || Ok(state.connection()?.book_images(id, state.import.limits)?)).await
}

/// Sends a book to a device, reporting progress on `on_progress`.
#[tauri::command]
pub async fn send_book(
    state: State<'_, AppState>,
    id: BookId,
    device: Device,
    options: SendOptions,
    on_progress: Channel<SendProgress>,
) -> Result<Sent, CommandError> {
    let state = state.inner().clone();
    blocking(move || send(&state, id, &device, &options, &reporter(on_progress))).await
}

/// Free space and the books sent to a device.
#[tauri::command]
pub async fn device_books(
    state: State<'_, AppState>,
    device: Device,
) -> Result<DeviceBooks, CommandError> {
    let state = state.inner().clone();
    blocking(move || books_on(&state, &device)).await
}

/// Deletes a book from a device; answers what is left on it.
#[tauri::command]
pub async fn remove_from_device(
    state: State<'_, AppState>,
    id: BookId,
    device: Device,
) -> Result<DeviceBooks, CommandError> {
    let state = state.inner().clone();
    blocking(move || {
        state.connection()?.remove_from_device(id, &device)?;
        books_on(&state, &device)
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::Mutex};

    use exlibrust_core::{BookFormat, DeviceProfile};

    use super::*;
    use crate::test_support::Fixture;

    fn reader(fixture: &Fixture) -> Device {
        let root = fixture.dir.join("reader");
        fs::create_dir_all(&root).unwrap();
        let mut profile = DeviceProfile::preset("generic").unwrap();
        profile.name = "reader".to_owned();
        profile.width = 300;
        profile.height = 400;
        profile.formats = vec![BookFormat::Cbz];
        profile.folder = "Books".to_owned();
        profile.path = Some(root.clone());
        Device::new(root, profile)
    }

    #[test]
    fn test_estimate_send_list_and_remove() {
        let fixture = Fixture::new("devices-flow");
        let device = reader(&fixture);
        let options = SendOptions::default();
        let refused = estimate(&fixture.state, fixture.epub, &device, &options).unwrap();
        assert!(refused.estimate.is_none());
        assert!(refused.problem.is_some());
        let estimated = estimate(&fixture.state, fixture.comic, &device, &options).unwrap();
        assert!(estimated.estimate.is_some());
        assert!(!estimated.on_device);

        let stages = Mutex::new(Vec::new());
        let sent = send(
            &fixture.state,
            fixture.comic,
            &device,
            &options,
            &|progress| {
                stages.lock().unwrap().push(progress.stage);
            },
        )
        .unwrap();
        assert!(sent.path.is_file());
        assert!(sent.size.is_some());
        assert!(!stages.into_inner().unwrap().is_empty());
        let again = send(&fixture.state, fixture.comic, &device, &options, &|_| {}).unwrap();
        assert_eq!(again.size, None);

        let books = books_on(&fixture.state, &device).unwrap();
        assert_eq!(books.copies.len(), 1);
        assert_eq!(books.copies[0].book_id, fixture.comic);
        fixture
            .state
            .connection()
            .unwrap()
            .remove_from_device(fixture.comic, &device)
            .unwrap();
        assert!(books_on(&fixture.state, &device).unwrap().copies.is_empty());
        assert!(send(&fixture.state, fixture.epub, &device, &options, &|_| {}).is_err());
    }
}
