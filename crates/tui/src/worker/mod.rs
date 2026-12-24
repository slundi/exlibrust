//! Background work: library queries, imports, edits, cover decoding, sends to
//! e-readers and the reader's book access run on tokio's blocking pool and
//! report back to the UI loop through a channel, so the UI never waits on the
//! disk.

mod bulk;
mod devices;
mod duplicates;
mod messages;
mod metadata;
mod pages;
mod session;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result, anyhow};
use exlibrust_core::{
    ApiKeys, BookId, DeviceProfile, HttpClient, ImportOptions, Library, Limits, RenameOptions,
};
// Names the worker tests reach through `use super::*`.
#[cfg(test)]
use exlibrust_core::{BookQuery, BookSummary, FieldSet, RemoveFiles};
pub use messages::{
    Candidates, FetchCounts, LoadedChapter, Message, OpenedBook, OpenedContent, Picture,
    RenamePlan, Request, Response, ScanStage, SyncCounts,
};
pub use pages::{Fit, PageView};
use ratatui_image::{
    picker::Picker,
    thread::{ResizeRequest, ThreadProtocol},
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::desktop;

/// Runs [`Request`]s in the background.
pub struct Worker {
    library: Arc<Mutex<Library>>,
    root: PathBuf,
    options: ImportOptions,
    picker: Arc<Picker>,
    resize: UnboundedSender<ResizeRequest>,
    messages: UnboundedSender<Message>,
    session: session::Shared,
    /// Keeps the reading progress of the latest request.
    progress: Arc<session::ProgressOrder>,
    /// Online providers, when the HTTP client could be built.
    online: Option<Arc<metadata::Online>>,
    /// Device profiles from the configuration.
    profiles: Arc<[DeviceProfile]>,
}

impl Worker {
    /// Takes ownership of the library. Must be called inside a tokio
    /// runtime: it spawns the task resizing covers.
    pub fn new(
        library: Library,
        options: ImportOptions,
        picker: Picker,
        messages: UnboundedSender<Message>,
    ) -> Self {
        let (resize, requests) = unbounded_channel();
        tokio::spawn(resize_covers(requests, messages.clone()));
        Self {
            root: library.root().to_path_buf(),
            library: Arc::new(Mutex::new(library)),
            options,
            picker: Arc::new(picker),
            resize,
            messages,
            session: session::Shared::default(),
            progress: Arc::default(),
            profiles: Arc::from([]),
            online: None,
        }
    }

    /// Sets the device profiles from the configuration (presets are always
    /// known).
    #[must_use]
    pub fn with_devices(mut self, profiles: Vec<DeviceProfile>) -> Self {
        self.profiles = profiles.into();
        self
    }

    /// Sets the HTTP client and API keys of the online metadata providers.
    #[must_use]
    pub fn with_online(mut self, client: HttpClient, keys: ApiKeys) -> Self {
        self.online = Some(Arc::new(metadata::Online::new(client, keys)));
        self
    }

    /// Starts `request` in the background; the answer arrives as a
    /// [`Message::Worker`].
    pub fn dispatch(&self, request: Request) {
        let messages = self.messages.clone();
        if metadata::is_metadata_request(&request) {
            let Some(online) = self.online.as_ref().map(Arc::clone) else {
                let message = "online metadata is unavailable (see the log)".to_owned();
                send(
                    &messages,
                    match request {
                        Request::FetchMetadata(id) => Response::FetchFailed { id, message },
                        Request::FetchMany(_) => Response::FetchedMany(FetchCounts::default()),
                        _ => Response::Failed(message),
                    },
                );
                return;
            };
            let resources = metadata::Resources {
                library: Arc::clone(&self.library),
                online,
                picker: Arc::clone(&self.picker),
                messages,
                thumbnail_height: self.options.thumbnail_height,
            };
            tokio::spawn(metadata::handle(resources, request));
            return;
        }
        match request {
            Request::OpenUrl(url) => {
                tokio::task::spawn_blocking(move || {
                    if let Err(error) = desktop::open_url(&url) {
                        log::warn!("cannot open {url}: {error}");
                        send(
                            &messages,
                            Response::Failed(format!("Cannot open {url}: {error}")),
                        );
                    }
                });
                return;
            }
            Request::Copy(text) => {
                tokio::task::spawn_blocking(move || match desktop::copy(&text) {
                    Ok(Some(program)) => log::debug!("copied with {program}"),
                    Ok(None) => log::debug!("no clipboard program: OSC 52 only"),
                    Err(error) => log::warn!("cannot copy: {error}"),
                });
                return;
            }
            _ => {}
        }
        if let Request::Import { paths, in_place } = request {
            let root = self.root.clone();
            let options = ImportOptions {
                in_place,
                ..self.options
            };
            tokio::task::spawn_blocking(move || {
                let response = import(&root, &paths, &options, &messages)
                    .unwrap_or_else(|error| Response::ImportFailed(format!("{error:#}")));
                send(&messages, response);
            });
            return;
        }
        if matches!(request, Request::SyncFolder) {
            let root = self.root.clone();
            let options = self.options;
            tokio::task::spawn_blocking(move || {
                let response = sync_folder(&root, &options, &messages).unwrap_or_else(|error| {
                    Response::ImportFailed(format!("sync of the library folder: {error:#}"))
                });
                send(&messages, response);
            });
            return;
        }
        if matches!(request, Request::FindDuplicates) {
            let root = self.root.clone();
            let limits = self.options.limits;
            tokio::task::spawn_blocking(move || {
                let response = duplicates::scan(&root, limits, &messages).unwrap_or_else(|error| {
                    log::error!("{error:#}");
                    Response::ScanFailed(format!("{error:#}"))
                });
                send(&messages, response);
            });
            return;
        }
        if devices::is_device_request(&request) {
            let root = self.root.clone();
            let profiles = Arc::clone(&self.profiles);
            let picker = Arc::clone(&self.picker);
            let limits = self.options.limits;
            tokio::task::spawn_blocking(move || {
                let resources = devices::Resources {
                    root: &root,
                    profiles: &profiles,
                    limits,
                    picker: &picker,
                    messages: &messages,
                };
                let response = devices::handle(&resources, request).unwrap_or_else(|error| {
                    log::error!("{error:#}");
                    Response::Failed(format!("{error:#}"))
                });
                send(&messages, response);
            });
            return;
        }
        if session::is_reader_request(&request) {
            let library = Arc::clone(&self.library);
            let shared = Arc::clone(&self.session);
            let progress = Arc::clone(&self.progress);
            let ticket = progress.ticket();
            let picker = Arc::clone(&self.picker);
            let limits = self.options.limits;
            tokio::task::spawn_blocking(move || {
                let resources = session::Resources {
                    library: &library,
                    session: &shared,
                    progress: &progress,
                    ticket,
                    picker: &picker,
                    limits,
                    messages: &messages,
                };
                if let Err(error) = session::handle(&resources, request) {
                    log::error!("{error:#}");
                    send(&messages, Response::Failed(format!("{error:#}")));
                }
            });
            return;
        }
        let library = Arc::clone(&self.library);
        if let Request::WriteMetadata(id) = request {
            let limits = self.options.limits;
            tokio::task::spawn_blocking(move || {
                let response = write_metadata(&library, id, limits).unwrap_or_else(|error| {
                    log::error!("{error:#}");
                    Response::Failed(format!("{error:#}"))
                });
                send(&messages, response);
            });
            return;
        }
        if let Request::WriteMetadataMany(ids) = request {
            let limits = self.options.limits;
            tokio::task::spawn_blocking(move || {
                let response =
                    bulk::write_many(&library, ids, limits, &messages).unwrap_or_else(|error| {
                        log::error!("{error:#}");
                        Response::Failed(format!("{error:#}"))
                    });
                send(&messages, response);
            });
            return;
        }
        let picker = Arc::clone(&self.picker);
        let resize = self.resize.clone();
        tokio::task::spawn_blocking(move || {
            let response = run(&library, request, &picker, &resize).unwrap_or_else(|error| {
                log::error!("{error:#}");
                Response::Failed(format!("{error:#}"))
            });
            send(&messages, response);
        });
    }
}

/// Writes the library metadata of a book into its EPUB file.
fn write_metadata(library: &Mutex<Library>, id: BookId, limits: Limits) -> Result<Response> {
    let mut library = library
        .lock()
        .map_err(|_| anyhow!("the library is unusable after a crash in another task"))?;
    let path = library
        .write_metadata_to_file(id, limits)
        .context("cannot write the metadata into the file")?;
    log::info!("book {id}: metadata written into {}", path.display());
    Ok(Response::MetadataWritten { id, path })
}

/// Executes every request but imports, holding the library lock.
fn run(
    library: &Mutex<Library>,
    request: Request,
    picker: &Picker,
    resize: &UnboundedSender<ResizeRequest>,
) -> Result<Response> {
    let mut library = library
        .lock()
        .map_err(|_| anyhow!("the library is unusable after a crash in another task"))?;
    Ok(match request {
        Request::Books { generation, query } => Response::Books {
            generation,
            books: library.books(&query)?,
        },
        Request::Book(id) => {
            let book = library.book(id)?;
            let cover = library
                .cover_path(id)?
                .and_then(|path| match image::open(&path) {
                    Ok(image) => Some(ThreadProtocol::new(
                        resize.clone(),
                        Some(picker.new_resize_protocol(image)),
                    )),
                    Err(error) => {
                        log::warn!("cannot decode the cover {}: {error}", path.display());
                        None
                    }
                });
            Response::Book {
                book: Box::new(book),
                cover,
            }
        }
        Request::Save { id, metadata, lock } => {
            library.set_metadata(id, &metadata, lock)?;
            Response::Saved(id)
        }
        Request::Remove { id, files } => {
            library.remove(id, files)?;
            Response::Removed(id)
        }
        Request::CheckFiles => {
            let check = library.check_files()?;
            for (id, path) in &check.missing {
                log::warn!("book {id}: missing file {}", path.display());
            }
            Response::Checked {
                missing: check.missing.len(),
                restored: check.restored.len(),
            }
        }
        Request::MarkedBooks(ids) => Response::MarkedBooks(
            ids.iter()
                .map(|id| library.book(*id))
                .collect::<exlibrust_core::Result<_>>()?,
        ),
        Request::BulkEdit { ids, edit } => {
            let report = library.bulk_edit(&ids, &edit)?;
            Response::BulkEdited {
                ids,
                changed: report.changed,
                renamed: report.renamed.len(),
            }
        }
        Request::PlanRenames { ids, folder } => bulk::plan(&library, ids, folder)?,
        Request::Rename { ids, folder } => {
            let options = RenameOptions {
                referenced_root: folder,
            };
            Response::Renamed(library.rename_files(&ids, &options)?)
        }
        request @ (Request::PlanMerge { .. }
        | Request::Merge { .. }
        | Request::DismissDuplicates(_)) => duplicates::handle(&mut library, request)?,
        Request::ApplyMatch {
            id,
            metadata,
            cover: None,
        } => {
            let changed = library.merge_metadata(id, &metadata)?;
            log::info!(
                "book {id}: match applied, {} changed",
                changed.bits().count_ones()
            );
            Response::MatchApplied {
                id,
                changed,
                cover: None,
            }
        }
        Request::FetchMetadata(_)
        | Request::CandidateCover { .. }
        | Request::FetchMany(_)
        | Request::ApplyCover { .. }
        | Request::ApplyMatch { cover: Some(_), .. } => {
            return Err(anyhow!("metadata fetches are dispatched apart"));
        }
        Request::FindDuplicates => return Err(anyhow!("scans run on their own connection")),
        Request::Import { .. } | Request::SyncFolder => {
            return Err(anyhow!("imports run on their own connection"));
        }
        Request::WriteMetadata(_) | Request::WriteMetadataMany(_) => {
            return Err(anyhow!("metadata writes are dispatched apart"));
        }
        other => return Err(anyhow!("reader request without a session: {other:?}")),
    })
}

/// Imports on a separate connection so the UI can keep browsing (SQLite WAL
/// allows readers during the import's writes).
fn import(
    root: &std::path::Path,
    paths: &[PathBuf],
    options: &ImportOptions,
    messages: &UnboundedSender<Message>,
) -> Result<Response> {
    let mut library = Library::open(root)
        .with_context(|| format!("cannot open the library {}", root.display()))?;
    log::info!("import of {paths:?} started");
    let report = library.import(paths, options, &|progress| {
        send(messages, Response::Progress(progress));
    })?;
    for duplicate in &report.duplicates {
        log::info!(
            "skipped {}: {:?} of book {}",
            duplicate.path.display(),
            duplicate.reason,
            duplicate.existing
        );
    }
    for failure in &report.failures {
        log::warn!(
            "cannot import {}: {}",
            failure.path.display(),
            failure.error
        );
    }
    log::info!(
        "import finished: {} added, {} duplicates, {} failures",
        report.added.len(),
        report.duplicates.len(),
        report.failures.len()
    );
    Ok(Response::Imported {
        added: report.added.len(),
        duplicates: report.duplicates.len(),
        failures: report.failures.len(),
    })
}

/// Syncs a referenced library with its folder on a separate connection,
/// like [`import`].
fn sync_folder(
    root: &std::path::Path,
    options: &ImportOptions,
    messages: &UnboundedSender<Message>,
) -> Result<Response> {
    let mut library = Library::open(root)
        .with_context(|| format!("cannot open the library {}", root.display()))?;
    let report = library.sync_folder(options, &|progress| {
        send(messages, Response::Progress(progress));
    })?;
    for (id, path) in &report.files.missing {
        log::warn!("book {id}: missing file {}", path.display());
    }
    for (id, path) in &report.relinked {
        log::info!("book {id}: file moved to {}", path.display());
    }
    for failure in &report.import.failures {
        log::warn!(
            "cannot import {}: {}",
            failure.path.display(),
            failure.error
        );
    }
    let counts = SyncCounts {
        added: report.import.added.len(),
        duplicates: report.import.duplicates.len(),
        failures: report.import.failures.len(),
        missing: report.files.missing.len(),
        restored: report.files.restored.len(),
        relinked: report.relinked.len(),
    };
    log::info!("library folder synced: {counts:?}");
    Ok(Response::Synced(counts))
}

/// Resizes and encodes covers off the UI thread.
async fn resize_covers(
    mut requests: UnboundedReceiver<ResizeRequest>,
    messages: UnboundedSender<Message>,
) {
    while let Some(request) = requests.recv().await {
        let messages = messages.clone();
        tokio::task::spawn_blocking(move || match request.resize_encode() {
            Ok(resized) => send(&messages, Response::Resized(resized)),
            Err(error) => log::warn!("cannot draw the cover: {error}"),
        });
    }
}

fn send(messages: &UnboundedSender<Message>, response: Response) {
    if messages.send(Message::Worker(response)).is_err() {
        log::debug!("the UI has quit, dropping a background result");
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod session_tests;

#[cfg(test)]
mod devices_tests;

#[cfg(test)]
mod duplicates_tests;

#[cfg(test)]
mod write_tests;

#[cfg(test)]
mod bulk_tests;

#[cfg(test)]
mod metadata_tests;
