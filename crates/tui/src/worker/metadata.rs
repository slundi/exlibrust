//! Online metadata: candidates for one book, their covers, matches and
//! covers applied, and certain matches applied to many books (filling
//! missing covers). Providers are asked from async tasks; the library is
//! reached on the blocking pool. The first fetch of a session prunes the
//! response cache.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use anyhow::{Context, Result, anyhow};
use exlibrust_core::{
    ApiKeys, AppliedMatch, BookId, BookMetadata, Candidate, Cover, FieldSet, HttpClient, Library,
    Provider,
    matching::{BookFetch, FetchDecision, Lookup, MatchTarget, lookup},
};
use ratatui_image::picker::Picker;
use tokio::sync::mpsc::UnboundedSender;

use super::{
    Candidates, FetchCounts, Message, Picture, Request, Response, send,
    session::{decode, fit},
};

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
    /// Height of the cover thumbnails, in pixels.
    pub(super) thumbnail_height: u32,
}

/// Whether `request` asks the online providers.
pub(super) fn is_metadata_request(request: &Request) -> bool {
    matches!(
        request,
        Request::FetchMetadata(_)
            | Request::CandidateCover { .. }
            | Request::FetchMany(_)
            | Request::ApplyCover { .. }
            | Request::ApplyMatch { cover: Some(_), .. }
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
        Request::ApplyCover { id, candidate } => {
            match apply_cover(&resources, id, &candidate).await {
                Ok(()) => Response::CoverApplied { id },
                Err(error) => {
                    log::warn!("book {id}: {error:#}");
                    Response::Failed(format!("Cannot apply the cover: {error:#}"))
                }
            }
        }
        Request::ApplyMatch {
            id,
            metadata,
            cover: Some(candidate),
        } => match apply_match(&resources, id, *metadata, &candidate).await {
            Ok(response) => response,
            Err(error) => Response::Failed(format!("Cannot apply the match: {error:#}")),
        },
        other => Response::Failed(format!("not a metadata request: {other:?}")),
    };
    send(&resources.messages, response);
}

/// Deletes old cached answers ([`HttpClient::prune_cache`]), once a
/// session, off the async threads.
fn prune_once(online: &Arc<Online>) {
    if online.pruned.swap(true, Ordering::Relaxed) {
        return;
    }
    let online = Arc::clone(online);
    tokio::task::spawn_blocking(move || match online.client.prune_cache() {
        Ok(0) => {}
        Ok(count) => log::info!("{count} old cached answers deleted"),
        Err(error) => log::warn!("cannot prune the response cache: {error}"),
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

/// A book and what the providers suited to it answered.
struct Searched {
    locked: FieldSet,
    has_cover: bool,
    target: MatchTarget,
    found: Lookup,
}

/// Asks the providers suited to the book.
async fn search(resources: &Resources, id: BookId) -> Result<Searched> {
    let book = with_library(&resources.library, move |library| library.book(id)).await?;
    let target = MatchTarget::from_book(&book);
    let found = ask_providers(resources, id, &target).await;
    Ok(Searched {
        locked: book.locked,
        has_cover: book.has_cover,
        target,
        found,
    })
}

/// Asks the providers suited to `target`, all at once.
async fn ask_providers(resources: &Resources, id: BookId, target: &MatchTarget) -> Lookup {
    let online = &resources.online;
    let providers = Provider::for_kind(target.kind, &online.client, &online.keys);
    let found = lookup(target, &providers).await;
    log::info!(
        "book {id}: {} candidates, {} providers failed",
        found.ranked.len(),
        found.failures.len()
    );
    found
}

/// The ranked candidates of the book, for the picker.
async fn candidates(resources: &Resources, id: BookId) -> Result<Candidates> {
    let Searched {
        locked,
        has_cover,
        target,
        found,
    } = search(resources, id).await?;
    let certain = found.certain(&target).is_some();
    Ok(Candidates {
        id,
        has_cover,
        locked,
        certain,
        failures: found.failures.iter().map(ToString::to_string).collect(),
        ranked: found.ranked,
        target,
    })
}

/// The cover of `candidate`, drawn to fit `size` cells.
async fn cover(
    resources: &Resources,
    candidate: &Candidate,
    size: (u16, u16),
) -> Result<Option<Picture>> {
    let online = &resources.online;
    let Some(cover) = Provider::cover_of(candidate, &online.client, &online.keys).await? else {
        return Ok(None);
    };
    let picker = Arc::clone(&resources.picker);
    let picture =
        tokio::task::spawn_blocking(move || fit(&picker, decode(&cover.data)?, size)).await??;
    Ok(Some(picture))
}

/// Downloads the cover of `candidate`.
async fn download_cover(resources: &Resources, candidate: &Candidate) -> Result<Cover> {
    let online = &resources.online;
    Provider::cover_of(candidate, &online.client, &online.keys)
        .await?
        .with_context(|| format!("{} has no cover for it", candidate.provider))
}

/// Downloads the cover of `candidate` and makes it the book's thumbnail.
async fn apply_cover(resources: &Resources, id: BookId, candidate: &Candidate) -> Result<()> {
    let cover = download_cover(resources, candidate).await?;
    let height = resources.thumbnail_height;
    with_library(&resources.library, move |library| {
        library.set_cover(id, &cover.data, height)
    })
    .await
}

/// Applies `metadata` and the downloaded `cover`, if any, to the book
/// ([`Library::apply_match`]).
async fn apply_with_cover(
    resources: &Resources,
    id: BookId,
    metadata: BookMetadata,
    cover: Option<Cover>,
) -> Result<AppliedMatch> {
    let height = resources.thumbnail_height;
    with_library(&resources.library, move |library| {
        let image = cover.as_ref().map(|cover| cover.data.as_slice());
        library.apply_match(id, &metadata, image, height)
    })
    .await
}

/// Applies a match chosen in the picker with the cover of `candidate`: the
/// metadata even when the cover fails.
async fn apply_match(
    resources: &Resources,
    id: BookId,
    metadata: BookMetadata,
    candidate: &Candidate,
) -> Result<Response> {
    let downloaded = download_cover(resources, candidate)
        .await
        .inspect_err(|error| log::warn!("book {id}: {error:#}"));
    let image = downloaded.as_ref().ok().cloned();
    let AppliedMatch { changed, cover } = apply_with_cover(resources, id, metadata, image).await?;
    let cover = match (downloaded, cover) {
        (Err(error), _) => Err(format!("{error:#}")),
        (Ok(_), Some(Err(error))) => Err(error.to_string()),
        (Ok(_), _) => Ok(()),
    };
    log::info!(
        "book {id}: match applied, {} changed, cover {}",
        changed.bits().count_ones(),
        if cover.is_ok() { "added" } else { "failed" }
    );
    Ok(Response::MatchApplied {
        id,
        changed,
        cover: Some(cover),
    })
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
            Ok(Outcome::Updated { cover }) => {
                counts.updated.push(id);
                counts.covers += usize::from(cover);
            }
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
    /// Its metadata changed, or it got a cover (`cover`).
    Updated {
        cover: bool,
    },
    Unchanged,
    Unsure,
}

/// Applies the certain match of one book, and its cover when the book has
/// none (a failed cover is logged, not fatal); the decision is core's
/// ([`BookFetch::decide`]).
async fn fetch_one(resources: &Resources, id: BookId) -> Result<Outcome> {
    let book = with_library(&resources.library, move |library| library.book(id)).await?;
    let fetch = BookFetch::new(&book);
    let found = ask_providers(resources, id, &fetch.target).await;
    let certain = match fetch.decide(&found) {
        FetchDecision::Apply(certain) => certain,
        FetchDecision::Unsure(_) | FetchDecision::NotFound => return Ok(Outcome::Unsure),
        FetchDecision::Failed(errors) => {
            let failures: Vec<String> = errors.iter().map(ToString::to_string).collect();
            return Err(anyhow!("{}", failures.join("; ")));
        }
    };
    let cover = match certain.cover {
        Some(candidate) => download_cover(resources, candidate)
            .await
            .inspect_err(|error| log::warn!("book {id}: {error:#}"))
            .ok(),
        None => None,
    };
    let applied = apply_with_cover(resources, id, certain.metadata, cover).await?;
    Ok(if applied.is_unchanged() {
        Outcome::Unchanged
    } else {
        Outcome::Updated {
            cover: applied.cover_added(),
        }
    })
}
