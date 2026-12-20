//! E-reader requests: detection, size estimates, sends and the list of books
//! on a device. Each runs on its own library connection (SQLite WAL), so a
//! long send never blocks browsing.

use std::path::Path;

use anyhow::{Context, Result};
use exlibrust_core::{
    BookId, Device, DeviceCopy, DeviceProfile, Library, Limits, SendOptions, SizeEstimate,
    device::detect,
};
use tokio::sync::mpsc::UnboundedSender;

use super::{Message, Request, Response, send};

/// What a device request needs from the worker.
pub(super) struct Resources<'worker> {
    /// Library location, to open a connection.
    pub root: &'worker Path,
    /// Device profiles from the configuration.
    pub profiles: &'worker [DeviceProfile],
    /// Archive limits.
    pub limits: Limits,
    /// Channel to the UI, for progress.
    pub messages: &'worker UnboundedSender<Message>,
}

/// Whether [`handle`] runs `request`.
pub(super) fn is_device_request(request: &Request) -> bool {
    matches!(
        request,
        Request::Devices
            | Request::Estimate { .. }
            | Request::Send { .. }
            | Request::DeviceBooks(_)
            | Request::RemoveFromDevice { .. }
    )
}

/// Runs a device request. Sends answer [`Response::SendFailed`] on error;
/// the others leave the error to the caller.
pub(super) fn handle(resources: &Resources<'_>, request: Request) -> Result<Response> {
    Ok(match request {
        Request::Devices => {
            let devices = detect(resources.profiles);
            log::info!(
                "devices found: {:?}",
                devices.iter().map(|device| &device.key).collect::<Vec<_>>()
            );
            Response::Devices(devices)
        }
        Request::Estimate {
            id,
            device,
            options,
        } => {
            let library = open(resources.root)?;
            let estimate = estimate(&library, id, &device, options, resources.limits);
            Response::Estimate {
                id,
                device: device.key,
                options,
                estimate,
            }
        }
        Request::Send {
            id,
            title,
            device,
            options,
        } => {
            let outcome = open(resources.root).and_then(|library| {
                library
                    .send_to_device(id, &device, options, resources.limits, &|progress| {
                        send(resources.messages, Response::SendProgress(progress));
                    })
                    .context("send failed")
            });
            match outcome {
                Ok(outcome) => {
                    log::info!("{title} → {}: {outcome:?}", device.key);
                    Response::Sent {
                        title,
                        device: device.label,
                        outcome,
                    }
                }
                Err(error) => {
                    log::error!("cannot send {title} to {}: {error:#}", device.key);
                    Response::SendFailed(format!("{error:#}"))
                }
            }
        }
        Request::DeviceBooks(device) => Response::DeviceBooks {
            copies: copies(&open(resources.root)?, &device.key)?,
            device: device.key,
        },
        Request::RemoveFromDevice { id, device } => {
            let library = open(resources.root)?;
            library.remove_from_device(id, &device)?;
            Response::DeviceBooks {
                copies: copies(&library, &device.key)?,
                device: device.key,
            }
        }
        other => anyhow::bail!("not a device request: {other:?}"),
    })
}

fn open(root: &Path) -> Result<Library> {
    Library::open(root).with_context(|| format!("cannot open the library {}", root.display()))
}

/// The estimate and whether the device already has this version, or why
/// the book cannot be sent there.
fn estimate(
    library: &Library,
    id: BookId,
    device: &Device,
    options: SendOptions,
    limits: Limits,
) -> Result<(SizeEstimate, bool), String> {
    let estimate = library
        .estimate_send(id, device, options, limits)
        .map_err(|error| error.to_string())?;
    let present = library
        .is_on_device(id, device, options)
        .map_err(|error| error.to_string())?;
    Ok((estimate, present))
}

fn copies(library: &Library, key: &str) -> Result<Vec<DeviceCopy>> {
    Ok(library.device_copies(key)?)
}
