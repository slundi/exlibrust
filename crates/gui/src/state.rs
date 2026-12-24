//! State shared by the commands (Tauri's managed state): the library behind
//! a mutex, what long jobs need to open their own connection, the online
//! providers, the book open in the reader and the last metadata candidates;
//! the settings a reload applies again, and the files waiting to be opened.
//!
//! Commands are thin: they clone the [`AppState`] (one `Arc`) into a
//! blocking task ([`blocking`]) or an async one (online providers) and call
//! plain functions that the tests call directly.

use std::{
    collections::HashMap,
    ops::Deref,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use anyhow::{Context, Result, anyhow};
use exlibrust_core::{
    ApiKeys, BookId, BookMetadata, ComicRecord, Config, DeviceProfile, EpubRecord, FieldSet,
    HttpClient, ImportOptions, Library, LibraryMode, ReaderOptions,
    config::Colours,
    http::ResponseCache,
    matching::{MatchTarget, Scored},
};
use serde::Serialize;
use tauri::ipc::{Channel, IpcResponse};

use crate::{commands::import::DropEvent, error::CommandError};

/// Everything the commands share; cheap to clone.
#[derive(Clone)]
pub struct AppState(Arc<Shared>);

impl Deref for AppState {
    type Target = Shared;

    fn deref(&self) -> &Shared {
        &self.0
    }
}

/// The shared state behind [`AppState`].
pub struct Shared {
    /// The catalogue, for short calls. Long jobs (imports, syncs, scans,
    /// sends) open their own connection on [`Shared::root`] (SQLite WAL).
    pub library: Mutex<Library>,
    /// Library folder.
    pub root: PathBuf,
    /// Managed or referenced.
    pub mode: LibraryMode,
    /// `[library] sync_on_start`: the front-end starts a folder sync.
    pub sync_on_start: bool,
    /// `[import]` options (thumbnail height, archive limits…).
    pub import: ImportOptions,
    /// `[reader]`, `[colours]` and `[devices]`: applied again on a reload.
    pub live: RwLock<Live>,
    /// Where the configuration was read from (for reloads).
    pub source: Mutex<Option<ConfigSource>>,
    /// Files to open in the reader (command line, a second launch).
    pub opening: Mutex<Opening>,
    /// Online providers, when the HTTP client could be built.
    pub online: Option<Online>,
    /// The book open in the reader.
    pub session: Mutex<Option<Session>>,
    /// The candidates of the last metadata search.
    pub candidates: Mutex<Option<Found>>,
    /// Latest generation of each stream of requests.
    pub generations: Generations,
    /// Where files dropped on the window are reported (`watch_drops`).
    pub drops: Mutex<Option<Channel<DropEvent>>>,
}

impl AppState {
    /// Opens (or creates) the library of `config` and sets up the online
    /// providers (without them when the HTTP client cannot be built).
    pub fn open(config: Config) -> Result<Self> {
        let cache = Config::http_cache_path()
            .map(ResponseCache::new)
            .inspect_err(|error| log::warn!("no response cache: {error}"))
            .ok();
        let online = HttpClient::new(config.online, cache)
            .inspect_err(|error| log::error!("online metadata unavailable: {error}"))
            .ok()
            .map(|client| Online::new(client, config.api_keys.clone()));
        Self::new(config, online)
    }

    /// Opens (or creates) the library of `config`, with `online` access.
    pub fn new(config: Config, online: Option<Online>) -> Result<Self> {
        let mut library = Library::open_or_create(&config.library_path, config.library_mode)
            .with_context(|| {
                format!("cannot open the library {}", config.library_path.display())
            })?;
        // Stored in the library, so the other connections use it too.
        library.set_pattern(config.library_pattern.clone())?;
        Ok(Self(Arc::new(Shared {
            root: library.root().to_path_buf(),
            mode: library.mode(),
            library: Mutex::new(library),
            sync_on_start: config.library_sync,
            import: config.import,
            live: RwLock::new(Live {
                reader: config.reader,
                colours: config.colours,
                profiles: config.devices,
            }),
            source: Mutex::default(),
            opening: Mutex::default(),
            online,
            session: Mutex::default(),
            candidates: Mutex::default(),
            generations: Generations::default(),
            drops: Mutex::default(),
        })))
    }

    /// The library, locked.
    pub fn library(&self) -> Result<MutexGuard<'_, Library>> {
        lock(&self.library)
    }

    /// A connection of its own, for a long job.
    pub fn connection(&self) -> Result<Library> {
        open_library(&self.root)
    }

    /// The settings a reload changes.
    pub fn live(&self) -> Result<RwLockReadGuard<'_, Live>> {
        self.live
            .read()
            .map_err(|_| anyhow!("the settings are unusable after a crash in another task"))
    }
}

/// Settings applied again when the configuration is reloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live {
    /// `[reader]` options.
    pub reader: ReaderOptions,
    /// `[colours]` roles.
    pub colours: Colours,
    /// Device profiles from the configuration (presets are always known).
    pub profiles: Vec<DeviceProfile>,
}

/// Where the configuration comes from, and what it was when last read.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigSource {
    /// The configuration file.
    pub path: PathBuf,
    /// `--library`, which overrides the file's library folder.
    pub library: Option<PathBuf>,
    /// The configuration as last read (`--library` applied).
    pub loaded: Config,
}

/// Files waiting to be opened, until the front-end watches them
/// (`watch_open_files`).
#[derive(Default)]
pub struct Opening {
    /// Where the files are sent.
    pub channel: Option<Channel<Vec<PathBuf>>>,
    /// Files that arrived before the front-end watched.
    pub pending: Vec<PathBuf>,
}

/// Opens the library at `root`.
pub fn open_library(root: &Path) -> Result<Library> {
    Library::open(root).with_context(|| format!("cannot open the library {}", root.display()))
}

/// The HTTP client of the providers and their API keys.
pub struct Online {
    /// Shared client (rate limits, cache).
    pub client: HttpClient,
    /// Comic Vine and Google Books keys.
    pub keys: ApiKeys,
    /// The response cache was pruned this session.
    pruned: AtomicBool,
}

impl Online {
    /// Online access through `client` with `keys`.
    pub fn new(client: HttpClient, keys: ApiKeys) -> Self {
        Self {
            client,
            keys,
            pruned: AtomicBool::new(false),
        }
    }

    /// Whether this is the first call of the session (the cache is pruned
    /// then).
    pub fn first_use(&self) -> bool {
        !self.pruned.swap(true, Ordering::Relaxed)
    }
}

/// An opened book.
pub struct Session {
    /// Its catalogue id: requests for another book are refused.
    pub book: BookId,
    /// The opened file.
    pub content: Content,
}

/// The record of the open book.
#[derive(Clone)]
pub enum Content {
    /// Chapters, resources and search.
    Epub(Arc<EpubRecord>),
    /// Pages and their sizes.
    Comic(Arc<Comic>),
}

/// An opened comic, the page sizes read so far (for spreads) and the page
/// thumbnails made so far (for the page strip).
pub struct Comic {
    /// The archive.
    pub record: ComicRecord,
    /// Pixel sizes by page index.
    pub sizes: Mutex<HashMap<usize, (u32, u32)>>,
    /// JPEG thumbnails by page index.
    pub thumbnails: Mutex<HashMap<usize, Arc<[u8]>>>,
}

/// The candidates of the last metadata search, for previews, applying one
/// and serving their covers.
pub struct Found {
    /// Book searched for.
    pub id: BookId,
    /// What the candidates were ranked against.
    pub target: MatchTarget,
    /// Fields protected from the match.
    pub locked: FieldSet,
    /// The book already has a cover (a match adds one only otherwise).
    pub has_cover: bool,
    /// Candidates, best first.
    pub ranked: Vec<Scored>,
}

impl Found {
    /// The current metadata of the book.
    pub fn current(&self) -> &BookMetadata {
        &self.target.metadata
    }
}

/// Requests whose answers go stale when a newer one is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    /// Book listings (search as you type, sort changes).
    Books,
    /// Searches in the open book.
    Search,
    /// Comic spreads (page turns).
    Pages,
}

/// The latest generation number the front-end sent for each [`Stream`]:
/// an older request is skipped, or its answer emptied, when a newer one
/// arrived meanwhile.
#[derive(Debug, Default)]
pub struct Generations {
    books: AtomicU64,
    search: AtomicU64,
    pages: AtomicU64,
}

impl Generations {
    fn counter(&self, stream: Stream) -> &AtomicU64 {
        match stream {
            Stream::Books => &self.books,
            Stream::Search => &self.search,
            Stream::Pages => &self.pages,
        }
    }

    /// Records `generation` as sent; whether it is the latest.
    pub fn begin(&self, stream: Stream, generation: u64) -> bool {
        self.counter(stream).fetch_max(generation, Ordering::AcqRel) <= generation
    }

    /// Whether no newer request of `stream` arrived after `generation`.
    pub fn is_current(&self, stream: Stream, generation: u64) -> bool {
        self.counter(stream).load(Ordering::Acquire) <= generation
    }
}

/// The answer of a request of a [`Stream`]: `value` is `None` when a newer
/// request made it stale (the front-end drops it).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Generated<T> {
    /// The generation the front-end sent.
    pub generation: u64,
    /// The answer, unless stale.
    pub value: Option<T>,
}

/// Runs `job` for the request `generation` of `stream`, unless a newer one
/// arrived before or while it ran.
pub fn generated<T>(
    generations: &Generations,
    stream: Stream,
    generation: u64,
    job: impl FnOnce() -> Result<T>,
) -> Result<Generated<T>> {
    if !generations.is_current(stream, generation) {
        return Ok(Generated {
            generation,
            value: None,
        });
    }
    let value = job()?;
    Ok(Generated {
        generation,
        value: generations.is_current(stream, generation).then_some(value),
    })
}

/// Runs `job` on the blocking pool, its error turned into a
/// [`CommandError`].
pub async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T, CommandError> {
    tauri::async_runtime::spawn_blocking(job)
        .await
        .map_err(|error| anyhow!("a background task failed: {error}"))?
        .map_err(CommandError::from)
}

/// A progress callback sending to `channel`; a closed channel (the window
/// went away) only stops the reports.
pub fn reporter<T: IpcResponse + Clone + Sync>(channel: Channel<T>) -> impl Fn(T) + Sync {
    move |progress| {
        if let Err(error) = channel.send(progress) {
            log::debug!("progress not delivered: {error}");
        }
    }
}

/// Locks `mutex`, failing if a task panicked while holding it.
pub fn lock<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>> {
    mutex
        .lock()
        .map_err(|_| anyhow!("shared state is unusable after a crash in another task"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_older_generations_go_stale() {
        let generations = Generations::default();
        assert!(generations.begin(Stream::Books, 2));
        assert!(!generations.begin(Stream::Books, 1));
        assert!(generations.is_current(Stream::Books, 2));
        assert!(!generations.is_current(Stream::Books, 1));
        // Streams are independent.
        assert!(generations.is_current(Stream::Search, 0));
    }

    #[test]
    fn test_generated_skips_or_empties_stale_requests() {
        let generations = Generations::default();
        generations.begin(Stream::Pages, 5);
        let skipped = generated(&generations, Stream::Pages, 4, || -> Result<u8> {
            panic!("a stale request must not run")
        })
        .unwrap();
        assert_eq!(skipped.value, None);
        let overtaken = generated(&generations, Stream::Pages, 5, || {
            generations.begin(Stream::Pages, 6);
            Ok(1)
        })
        .unwrap();
        assert_eq!(overtaken.value, None);
        let current = generated(&generations, Stream::Pages, 6, || Ok(2)).unwrap();
        assert_eq!(current.value, Some(2));
        assert_eq!(
            serde_json::to_value(&current).unwrap(),
            serde_json::json!({ "generation": 6, "value": 2 })
        );
    }

    #[test]
    fn test_reporter_forwards_to_the_channel() {
        let received = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&received);
        let channel: Channel<u32> = Channel::new(move |body| {
            if let tauri::ipc::InvokeResponseBody::Json(json) = body {
                sink.lock().unwrap().push(json);
            }
            Ok(())
        });
        let report = reporter(channel);
        report(1);
        report(2);
        assert_eq!(*received.lock().unwrap(), ["1", "2"]);
    }

    #[test]
    fn test_online_prunes_once() {
        let client = HttpClient::new(exlibrust_core::HttpOptions::default(), None).unwrap();
        let online = Online::new(client, ApiKeys::default());
        assert!(online.first_use());
        assert!(!online.first_use());
    }
}
