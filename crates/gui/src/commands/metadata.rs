//! Online metadata: the ranked candidates of one book (kept in the state for
//! previews, applying one and serving their covers), a candidate's cover
//! applied, and certain matches applied to many books with progress.
//! Providers run as async tasks on Tauri's tokio runtime; the library is
//! reached on the blocking pool.

use anyhow::{Context, Result, anyhow};
use exlibrust_core::{
    AppliedMatch, BookId, BookMetadata, Candidate, Cover, FieldSet, Library, Provider, SearchQuery,
    library::merge_incoming,
    matching::{
        BookFetch, FetchDecision, Lookup, MatchTarget, Scored, combine, cover_source, lookup,
    },
};
use serde::Serialize;
use tauri::{State, ipc::Channel};

use crate::{
    commands::library::Count,
    error::{CommandError, ErrorKind, reject},
    state::{AppState, Found, Online, lock, reporter},
};

/// The candidates of a book, best first.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Candidates {
    /// Book searched for.
    pub id: BookId,
    /// The book already has a cover.
    pub has_cover: bool,
    /// Fields a match leaves alone.
    pub locked: FieldSet,
    /// Index of the candidate certain enough to apply without asking.
    pub certain: Option<usize>,
    /// What was searched (`None`: the book has no ISBN, title or series).
    pub query: Option<SearchQuery>,
    /// Providers that failed (quota, network, offline without a cached
    /// answer…).
    pub failures: Vec<String>,
    /// Providers suited to the book left out for want of an API key.
    pub missing_key: Vec<&'static str>,
    /// Candidates with their scores and reasons.
    pub ranked: Vec<Scored>,
}

/// What applying a candidate makes of the book.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MatchPreview {
    /// The resulting metadata (locked fields kept).
    pub metadata: BookMetadata,
    /// Fields that change.
    pub changed: FieldSet,
    /// Index of the candidate whose cover is added (the book has none).
    pub cover: Option<usize>,
}

/// What applying a candidate did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MatchApplied {
    /// Fields that changed.
    pub changed: FieldSet,
    /// A cover was added.
    pub cover_added: bool,
    /// Why the cover could not be added (the metadata still was).
    pub cover_error: Option<String>,
}

/// What a fetch on many books did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FetchCounts {
    /// Books whose metadata changed or that got a cover.
    pub updated: Vec<BookId>,
    /// Covers added.
    pub covers: usize,
    /// Certain matches that changed nothing.
    pub unchanged: usize,
    /// No certain match: to pick by hand.
    pub unsure: usize,
    /// Every provider failed.
    pub failed: usize,
}

/// The online providers, or why there are none.
fn online(state: &AppState) -> Result<&Online> {
    let online = state.online.as_ref().ok_or_else(|| {
        reject(
            ErrorKind::Unavailable,
            "online metadata is unavailable (see the log)",
        )
    })?;
    if online.first_use() {
        prune(state.clone());
    }
    Ok(online)
}

/// Deletes old cached answers, once a session, off the async threads.
fn prune(state: AppState) {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(online) = &state.online else {
            return;
        };
        match online.client.prune_cache() {
            Ok(0) => {}
            Ok(count) => log::info!("{count} old cached answers deleted"),
            Err(error) => log::warn!("cannot prune the response cache: {error}"),
        }
    });
}

/// Runs `job` on the library from the blocking pool.
async fn with_library<T: Send + 'static>(
    state: &AppState,
    job: impl FnOnce(&mut Library) -> exlibrust_core::Result<T> + Send + 'static,
) -> Result<T> {
    let state = state.clone();
    tauri::async_runtime::spawn_blocking(move || Ok(job(&mut *state.library()?)?))
        .await
        .map_err(|error| anyhow!("a background task failed: {error}"))?
}

/// Asks the providers suited to `target`, all at once.
async fn ask(online: &Online, id: BookId, target: &MatchTarget) -> Lookup {
    let providers = Provider::for_kind(target.kind, &online.client, &online.keys);
    let found = lookup(target, &providers).await;
    log::info!(
        "book {id}: {} candidates, {} providers failed",
        found.ranked.len(),
        found.failures.len()
    );
    found
}

/// Searches the providers for a book; the candidates are kept for
/// [`preview`], [`apply`] and their covers.
pub async fn search(state: &AppState, id: BookId) -> Result<Candidates> {
    let online = online(state)?;
    let book = with_library(state, move |library| library.book(id)).await?;
    let target = MatchTarget::from_book(&book);
    let found = ask(online, id, &target).await;
    let certain = found.certain(&target).and_then(|certain| {
        found
            .ranked
            .iter()
            .position(|scored| std::ptr::eq(scored, certain.chosen))
    });
    let candidates = Candidates {
        id,
        has_cover: book.has_cover,
        locked: book.locked,
        certain,
        query: target.search_query(),
        failures: found.failures.iter().map(ToString::to_string).collect(),
        missing_key: Provider::missing_key(target.kind, &online.client, &online.keys),
        ranked: found.ranked.clone(),
    };
    *lock(&state.candidates)? = Some(Found {
        id,
        target,
        locked: book.locked,
        has_cover: book.has_cover,
        ranked: found.ranked,
    });
    Ok(candidates)
}

/// Runs `job` on the kept candidates of book `id`.
fn with_found<T>(state: &AppState, id: BookId, job: impl FnOnce(&Found) -> Result<T>) -> Result<T> {
    let found = lock(&state.candidates)?;
    let found = found
        .as_ref()
        .filter(|found| found.id == id)
        .ok_or_else(|| {
            reject(
                ErrorKind::Unavailable,
                "search the providers for this book first",
            )
        })?;
    job(found)
}

/// Candidate `index` of `found`.
fn chosen(found: &Found, index: usize) -> Result<&Scored> {
    found
        .ranked
        .get(index)
        .ok_or_else(|| reject(ErrorKind::NotFound, format!("no candidate {index}")))
}

/// Index of `candidate` in `found`.
fn index_of(found: &Found, candidate: &Candidate) -> Option<usize> {
    found
        .ranked
        .iter()
        .position(|scored| std::ptr::eq(&scored.candidate, candidate))
}

/// What applying candidate `index` (with the candidates agreeing with it)
/// makes of book `id`.
pub fn preview(state: &AppState, id: BookId, index: usize) -> Result<MatchPreview> {
    with_found(state, id, |found| {
        let scored = chosen(found, index)?;
        let incoming = combine(&found.target, &found.ranked, scored);
        let (metadata, changed) = merge_incoming(found.current(), &incoming, found.locked);
        let cover = if found.has_cover {
            None
        } else {
            cover_source(&found.target, &found.ranked, scored)
                .and_then(|candidate| index_of(found, candidate))
        };
        Ok(MatchPreview {
            metadata,
            changed,
            cover,
        })
    })
}

/// The cover of candidate `index` of the last search.
pub async fn candidate_cover(state: &AppState, index: usize) -> Result<Option<Cover>> {
    let candidate = {
        let found = lock(&state.candidates)?;
        let found = found
            .as_ref()
            .ok_or_else(|| reject(ErrorKind::NotFound, "no candidates"))?;
        chosen(found, index)?.candidate.clone()
    };
    let online = online(state)?;
    Ok(Provider::cover_of(&candidate, &online.client, &online.keys).await?)
}

/// Downloads the cover of `candidate`.
async fn download(online: &Online, candidate: &Candidate) -> Result<Cover> {
    Provider::cover_of(candidate, &online.client, &online.keys)
        .await?
        .with_context(|| format!("{} has no cover for it", candidate.provider))
}

/// Applies `metadata` and the downloaded `cover`, if any.
async fn apply_with_cover(
    state: &AppState,
    id: BookId,
    metadata: BookMetadata,
    cover: Option<Cover>,
) -> Result<AppliedMatch> {
    let height = state.import.thumbnail_height;
    with_library(state, move |library| {
        let image = cover.as_ref().map(|cover| cover.data.as_slice());
        library.apply_match(id, &metadata, image, height)
    })
    .await
}

/// Applies candidate `index` (combined with the agreeing ones) to book
/// `id`, with a cover when the book has none: the metadata even when the
/// cover fails.
pub async fn apply(state: &AppState, id: BookId, index: usize) -> Result<MatchApplied> {
    let (metadata, cover) = with_found(state, id, |found| {
        let scored = chosen(found, index)?;
        let cover = (!found.has_cover)
            .then(|| cover_source(&found.target, &found.ranked, scored))
            .flatten()
            .cloned();
        Ok((combine(&found.target, &found.ranked, scored), cover))
    })?;
    let mut cover_error = None;
    let image = match cover {
        Some(candidate) => match download(online(state)?, &candidate).await {
            Ok(image) => Some(image),
            Err(error) => {
                log::warn!("book {id}: {error:#}");
                cover_error = Some(format!("{error:#}"));
                None
            }
        },
        None => None,
    };
    let applied = apply_with_cover(state, id, metadata, image).await?;
    if let Some(Err(error)) = &applied.cover {
        cover_error = Some(error.to_string());
    }
    log::info!(
        "book {id}: match applied, {} changed",
        applied.changed.bits().count_ones()
    );
    Ok(MatchApplied {
        changed: applied.changed,
        cover_added: applied.cover_added(),
        cover_error,
    })
}

/// Makes the cover of candidate `index` the book's.
pub async fn apply_cover(state: &AppState, id: BookId, index: usize) -> Result<()> {
    let candidate = with_found(state, id, |found| {
        Ok(chosen(found, index)?.candidate.clone())
    })?;
    let cover = download(online(state)?, &candidate).await?;
    let height = state.import.thumbnail_height;
    with_library(state, move |library| {
        library.set_cover(id, &cover.data, height)
    })
    .await
}

/// What happened to one book of [`fetch_many`].
enum Outcome {
    Updated { cover: bool },
    Unchanged,
    Unsure,
}

/// Applies the certain match of each book, one after the other (the
/// library locked one book at a time).
pub async fn fetch_many(
    state: &AppState,
    ids: &[BookId],
    progress: &(dyn Fn(Count) + Sync),
) -> Result<FetchCounts> {
    let online = online(state)?;
    let mut counts = FetchCounts::default();
    for (done, id) in ids.iter().copied().enumerate() {
        progress(Count {
            done,
            total: ids.len(),
        });
        match fetch_one(state, online, id).await {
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
    progress(Count {
        done: ids.len(),
        total: ids.len(),
    });
    log::info!("metadata fetched for {} books: {counts:?}", ids.len());
    Ok(counts)
}

/// Applies the certain match of one book, and its cover when the book has
/// none (core's decision, [`BookFetch::decide`]).
async fn fetch_one(state: &AppState, online: &Online, id: BookId) -> Result<Outcome> {
    let book = with_library(state, move |library| library.book(id)).await?;
    let fetch = BookFetch::new(&book);
    let found = ask(online, id, &fetch.target).await;
    let certain = match fetch.decide(&found) {
        FetchDecision::Apply(certain) => certain,
        FetchDecision::Unsure(_) | FetchDecision::NotFound => return Ok(Outcome::Unsure),
        FetchDecision::Failed(errors) => {
            let failures: Vec<String> = errors.iter().map(ToString::to_string).collect();
            return Err(anyhow!("{}", failures.join("; ")));
        }
    };
    let cover = match certain.cover {
        Some(candidate) => download(online, candidate)
            .await
            .inspect_err(|error| log::warn!("book {id}: {error:#}"))
            .ok(),
        None => None,
    };
    let applied = apply_with_cover(state, id, certain.metadata, cover).await?;
    Ok(if applied.is_unchanged() {
        Outcome::Unchanged
    } else {
        Outcome::Updated {
            cover: applied.cover_added(),
        }
    })
}

/// Searches the providers for a book.
#[tauri::command]
pub async fn fetch_candidates(
    state: State<'_, AppState>,
    id: BookId,
) -> Result<Candidates, CommandError> {
    Ok(search(&state, id).await?)
}

/// What applying candidate `index` makes of the book.
#[tauri::command]
pub async fn preview_match(
    state: State<'_, AppState>,
    id: BookId,
    index: usize,
) -> Result<MatchPreview, CommandError> {
    Ok(preview(&state, id, index)?)
}

/// Applies candidate `index` to the book.
#[tauri::command]
pub async fn apply_match(
    state: State<'_, AppState>,
    id: BookId,
    index: usize,
) -> Result<MatchApplied, CommandError> {
    Ok(apply(&state, id, index).await?)
}

/// Makes the cover of candidate `index` the book's.
#[tauri::command]
pub async fn apply_candidate_cover(
    state: State<'_, AppState>,
    id: BookId,
    index: usize,
) -> Result<(), CommandError> {
    Ok(apply_cover(&state, id, index).await?)
}

/// Applies the certain match of each book, reporting progress on
/// `on_progress`.
#[tauri::command]
pub async fn fetch_metadata_many(
    state: State<'_, AppState>,
    ids: Vec<BookId>,
    on_progress: Channel<Count>,
) -> Result<FetchCounts, CommandError> {
    let state = state.inner().clone();
    Ok(fetch_many(&state, &ids, &reporter(on_progress)).await?)
}

#[cfg(test)]
mod tests {
    use exlibrust_core::{BookMetadata, matching::rank};

    use super::*;
    use crate::test_support::Fixture;

    fn run<T>(future: impl Future<Output = T>) -> T {
        tauri::async_runtime::block_on(future)
    }

    /// Candidates for "Dune" kept as if a search had found them.
    fn keep(fixture: &Fixture) {
        let book = fixture.state.library().unwrap().book(fixture.epub).unwrap();
        let target = MatchTarget::from_book(&book);
        let candidate = |provider, year, cover_url: Option<&str>| Candidate {
            provider,
            provider_id: "1".into(),
            metadata: BookMetadata {
                title: Some("Dune".into()),
                authors: vec!["Frank Herbert".into()],
                year: Some(year),
                ..BookMetadata::default()
            },
            cover_url: cover_url.map(str::to_owned),
        };
        let ranked = rank(
            &target,
            [
                candidate("openlibrary", 1965, Some("https://covers.example/dune.jpg")),
                candidate("google_books", 1990, None),
            ],
        );
        *fixture.state.candidates.lock().unwrap() = Some(Found {
            id: fixture.epub,
            target,
            locked: book.locked,
            // As for a book without a cover: a match adds one.
            has_cover: false,
            ranked,
        });
    }

    #[test]
    fn test_search_offline_reports_the_failures() {
        let fixture = Fixture::new("metadata-offline");
        let found = run(search(&fixture.state, fixture.epub)).unwrap();
        assert!(found.ranked.is_empty());
        assert_eq!(found.certain, None);
        assert!(!found.failures.is_empty());
        assert!(
            found
                .failures
                .iter()
                .any(|failure| failure.contains("offline"))
        );
        assert!(fixture.state.candidates.lock().unwrap().is_some());
    }

    #[test]
    fn test_search_says_what_was_searched_and_which_providers_need_a_key() {
        let fixture = Fixture::new("metadata-query");
        let book = run(search(&fixture.state, fixture.epub)).unwrap();
        assert_eq!(
            book.query,
            Some(SearchQuery::Text {
                title: "Dune".into(),
                author: Some("Frank Herbert".into()),
            })
        );
        assert!(book.missing_key.is_empty());
        let comic = run(search(&fixture.state, fixture.comic)).unwrap();
        assert_eq!(comic.missing_key, ["comicvine"]);
        let json = serde_json::to_value(&book).unwrap();
        assert_eq!(json["query"]["text"]["title"], "Dune");
    }

    #[test]
    fn test_preview_shows_changes_and_the_added_cover() {
        let fixture = Fixture::new("metadata-preview");
        assert_eq!(
            CommandError::from(preview(&fixture.state, fixture.epub, 0).unwrap_err()).kind,
            ErrorKind::Unavailable
        );
        keep(&fixture);
        let preview = preview(&fixture.state, fixture.epub, 0).unwrap();
        assert!(preview.changed.contains(FieldSet::YEAR));
        assert_eq!(preview.metadata.title.as_deref(), Some("Dune"));
        assert_eq!(preview.cover, Some(0));
        assert!(super::preview(&fixture.state, fixture.epub, 7).is_err());
        assert!(super::preview(&fixture.state, fixture.comic, 0).is_err());
    }

    #[test]
    fn test_apply_keeps_the_metadata_when_the_cover_fails() {
        let fixture = Fixture::new("metadata-apply");
        keep(&fixture);
        let applied = run(apply(&fixture.state, fixture.epub, 0)).unwrap();
        assert!(applied.changed.contains(FieldSet::YEAR));
        assert!(!applied.cover_added);
        assert!(applied.cover_error.is_some());
        let book = fixture.state.library().unwrap().book(fixture.epub).unwrap();
        assert!(book.metadata.year.is_some());
        assert!(run(apply_cover(&fixture.state, fixture.epub, 0)).is_err());
        assert!(run(candidate_cover(&fixture.state, 0)).is_err());
    }

    #[test]
    fn test_fetch_many_counts_failures_and_reports_progress() {
        let fixture = Fixture::new("metadata-many");
        let reports = std::sync::Mutex::new(Vec::new());
        let counts = run(fetch_many(
            &fixture.state,
            &[fixture.epub, fixture.comic],
            &|count| reports.lock().unwrap().push(count),
        ))
        .unwrap();
        assert_eq!(counts.failed, 2);
        assert!(counts.updated.is_empty());
        assert_eq!(
            reports.into_inner().unwrap().last(),
            Some(&Count { done: 2, total: 2 })
        );
    }
}
