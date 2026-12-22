//! Online metadata: candidates for one book, their covers, and certain
//! matches applied to many books. Providers are asked from async tasks; the
//! library is reached on the blocking pool. The first fetch of a session
//! prunes the response cache.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use anyhow::{Context, Result, anyhow};
use exlibrust_core::{
    ApiKeys, BookId, Candidate, HttpClient, Library, Provider, SearchProvider,
    matching::{MatchTarget, auto_pick, combine, lookup},
};
use ratatui_image::picker::Picker;
use tokio::sync::mpsc::UnboundedSender;

use super::{
    Candidates, FetchCounts, Message, Picture, Request, Response, send,
    session::{decode, fit},
};

/// Cached answers are pruned when older than this many cache lifetimes:
/// answers past their lifetime still serve when a provider is down.
const PRUNE_AFTER_LIFETIMES: u32 = 4;

/// The HTTP client of the providers and their API keys.
#[derive(Debug)]
pub struct Online {
    /// Shared client (rate limits, cache).
    pub client: HttpClient,
    /// Comic Vine and Google Books keys.
    pub keys: ApiKeys,
    /// The cache was pruned this session.
    pub pruned: AtomicBool,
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
}

/// What the metadata requests need.
pub(super) struct Resources {
    pub(super) library: Arc<Mutex<Library>>,
    pub(super) online: Arc<Online>,
    pub(super) picker: Arc<Picker>,
    pub(super) messages: UnboundedSender<Message>,
}

/// Whether `request` asks the online providers.
pub(super) fn is_metadata_request(request: &Request) -> bool {
    matches!(
        request,
        Request::FetchMetadata(_) | Request::CandidateCover { .. } | Request::FetchMany(_)
    )
}

/// Runs a metadata request; its answer goes to the UI loop.
pub(super) async fn handle(resources: Resources, request: Request) {
    prune_once(&resources.online);
    let response = match request {
        Request::FetchMetadata(id) => match candidates(&resources, id).await {
            Ok(found) => Response::Candidates(Box::new(found)),
            Err(error) => {
                log::error!("book {id}: {error:#}");
                Response::FetchFailed {
                    id,
                    message: format!("{error:#}"),
                }
            }
        },
        Request::CandidateCover {
            id,
            index,
            candidate,
            size,
        } => Response::CandidateCover {
            id,
            index,
            picture: cover(&resources, &candidate, size)
                .await
                .inspect_err(|error| log::warn!("cover of {}: {error:#}", candidate.provider))
                .ok()
                .flatten(),
        },
        Request::FetchMany(ids) => Response::FetchedMany(fetch_many(&resources, &ids).await),
        other => Response::Failed(format!("not a metadata request: {other:?}")),
    };
    send(&resources.messages, response);
}

/// Deletes old cached answers, once a session, off the async threads (not
/// offline: the cache is all there is then).
fn prune_once(online: &Arc<Online>) {
    let options = online.client.options();
    if options.offline || online.pruned.swap(true, Ordering::Relaxed) {
        return;
    }
    let max_age = options.cache_ttl.saturating_mul(PRUNE_AFTER_LIFETIMES);
    let online = Arc::clone(online);
    tokio::task::spawn_blocking(move || {
        if let Some(cache) = online.client.cache() {
            match cache.prune(max_age) {
                Ok(0) => {}
                Ok(count) => log::info!("{count} old cached answers deleted"),
                Err(error) => log::warn!("cannot prune the response cache: {error}"),
            }
        }
    });
}

/// Runs `job` on the library from the blocking pool.
async fn with_library<T: Send + 'static>(
    library: &Arc<Mutex<Library>>,
    job: impl FnOnce(&mut Library) -> exlibrust_core::Result<T> + Send + 'static,
) -> Result<T> {
    let library = Arc::clone(library);
    tokio::task::spawn_blocking(move || {
        let mut library = library
            .lock()
            .map_err(|_| anyhow!("the library is unusable after a crash in another task"))?;
        Ok(job(&mut library)?)
    })
    .await?
}

/// Asks the providers suited to the book, ranks their candidates.
async fn candidates(resources: &Resources, id: BookId) -> Result<Candidates> {
    let book = with_library(&resources.library, move |library| library.book(id)).await?;
    let target = MatchTarget::from_book(&book);
    let online = &resources.online;
    let providers = Provider::for_kind(target.kind, &online.client, &online.keys);
    let found = lookup(&target, &providers).await;
    log::info!(
        "book {id}: {} candidates, {} providers failed",
        found.ranked.len(),
        found.failures.len()
    );
    let certain = auto_pick(&target, &found.ranked).is_some();
    Ok(Candidates {
        id,
        target,
        locked: book.locked,
        ranked: found.ranked,
        certain,
        failures: found.failures.iter().map(ToString::to_string).collect(),
    })
}

/// The cover of `candidate`, drawn to fit `size` cells.
async fn cover(
    resources: &Resources,
    candidate: &Candidate,
    size: (u16, u16),
) -> Result<Option<Picture>> {
    let online = &resources.online;
    let provider = Provider::all(&online.client, &online.keys)
        .into_iter()
        .find(|provider| provider.name() == candidate.provider)
        .with_context(|| format!("unknown provider {}", candidate.provider))?;
    let Some(cover) = exlibrust_core::CoverProvider::cover(&provider, candidate).await? else {
        return Ok(None);
    };
    let picker = Arc::clone(&resources.picker);
    let picture =
        tokio::task::spawn_blocking(move || fit(&picker, decode(&cover.data)?, size)).await??;
    Ok(Some(picture))
}

/// Applies the certain match of each book, one after the other.
async fn fetch_many(resources: &Resources, ids: &[BookId]) -> FetchCounts {
    let mut counts = FetchCounts::default();
    for (done, id) in ids.iter().copied().enumerate() {
        send(
            &resources.messages,
            Response::FetchProgress {
                done,
                total: ids.len(),
            },
        );
        match fetch_one(resources, id).await {
            Ok(Outcome::Updated) => counts.updated.push(id),
            Ok(Outcome::Unchanged) => counts.unchanged += 1,
            Ok(Outcome::Unsure) => counts.unsure += 1,
            Err(error) => {
                log::warn!("book {id}: {error:#}");
                counts.failed += 1;
            }
        }
    }
    log::info!("metadata fetched for {} books: {counts:?}", ids.len());
    counts
}

/// What happened to one book of [`fetch_many`].
enum Outcome {
    Updated,
    Unchanged,
    Unsure,
}

async fn fetch_one(resources: &Resources, id: BookId) -> Result<Outcome> {
    let found = candidates(resources, id).await?;
    if !found.certain {
        if found.ranked.is_empty() && !found.failures.is_empty() {
            return Err(anyhow!("{}", found.failures.join("; ")));
        }
        return Ok(Outcome::Unsure);
    }
    let metadata = combine(&found.target, &found.ranked, &found.ranked[0]);
    let changed = with_library(&resources.library, move |library| {
        library.merge_metadata(id, &metadata)
    })
    .await?;
    Ok(if changed.is_empty() {
        Outcome::Unchanged
    } else {
        Outcome::Updated
    })
}
