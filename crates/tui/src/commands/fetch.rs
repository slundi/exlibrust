//! `fetch-metadata`: online metadata for books of the library. Certain
//! matches are applied (or only reported with `--dry-run`), with their cover
//! when the book has none, and written into the EPUB files with `--write`;
//! the other books are listed with their best candidates, to be chosen in
//! the terminal UI.

use std::{collections::BTreeMap, path::PathBuf};

use anyhow::Result;
use exlibrust_core::{
    ApiKeys, Book, BookFormat, BookId, Candidate, Config, Cover, FieldSet, HttpClient, Library,
    Limits, Provider,
    http::ResponseCache,
    library::merge_incoming,
    matching::{BookFetch, CertainMatch, FetchDecision, Lookup, MatchTarget, Scored, lookup},
};
use tokio::runtime::Runtime;

use super::{Output, Status, json::Json, show_progress};
use crate::app::{fetch_view::provider_name, plural, view::FIELD_NAMES};

/// Candidates shown for a book without a certain match.
const SHOWN: usize = 3;

/// How `fetch-metadata` runs.
#[derive(Debug, Clone, Copy)]
pub struct FetchOptions {
    /// Report what would change, change nothing.
    pub dry_run: bool,
    /// Write the new metadata into the EPUB files.
    pub write: bool,
    /// JSON report instead of text.
    pub json: bool,
    /// Archive limits, for rewriting the EPUB files.
    pub limits: Limits,
    /// Height of the cover thumbnails, in pixels.
    pub thumbnail_height: u32,
}

/// Where `fetch-metadata` gets its answers: the online providers, or
/// scripted ones in tests.
pub trait Sources {
    /// The ranked candidates for `target`.
    fn lookup(&mut self, target: &MatchTarget) -> Lookup;

    /// The cover of `candidate`.
    ///
    /// # Errors
    ///
    /// Network, quota or offline errors, an answer that is not an image.
    fn cover(&mut self, candidate: &Candidate) -> exlibrust_core::Result<Option<Cover>>;
}

/// The providers suited to each book, through one HTTP client.
struct Online<'keys> {
    client: HttpClient,
    keys: &'keys ApiKeys,
    runtime: Runtime,
}

impl Sources for Online<'_> {
    fn lookup(&mut self, target: &MatchTarget) -> Lookup {
        let providers = Provider::for_kind(target.kind, &self.client, self.keys);
        self.runtime.block_on(lookup(target, &providers))
    }

    fn cover(&mut self, candidate: &Candidate) -> exlibrust_core::Result<Option<Cover>> {
        self.runtime
            .block_on(Provider::cover_of(candidate, &self.client, self.keys))
    }
}

/// What happened to one book.
#[derive(Debug)]
enum Outcome {
    /// A certain match changed (or would change) these fields, or gave the
    /// book a cover.
    Updated {
        provider: &'static str,
        changed: FieldSet,
        /// A cover was (or would be) added: the book had none.
        cover: bool,
        /// The EPUB written (`--write`), or why it could not be.
        written: Option<Result<PathBuf, String>>,
    },
    /// A certain match, already applied.
    Unchanged { provider: &'static str },
    /// Candidates, none certain: the best ones.
    Unsure(Vec<Scored>),
    /// The providers found nothing.
    NotFound,
    /// No ISBN, title or series to search.
    NothingToSearch,
    /// The book could not be read or changed, or every provider failed.
    Failed(String),
}

/// One book of the report.
#[derive(Debug)]
struct Report {
    id: BookId,
    title: String,
    outcome: Outcome,
    /// Providers that failed while others answered, a cover that could not
    /// be added.
    warnings: Vec<String>,
}

impl Report {
    fn failed(&self) -> bool {
        matches!(
            self.outcome,
            Outcome::Failed(_)
                | Outcome::Updated {
                    written: Some(Err(_)),
                    ..
                }
        )
    }
}

/// Fetches the books' metadata from the providers suited to each (the
/// configuration's HTTP settings, cache and API keys), after pruning the
/// response cache.
///
/// # Errors
///
/// HTTP client or runtime set-up errors, database or output errors.
pub fn online(
    library: &mut Library,
    ids: &[BookId],
    config: &Config,
    options: FetchOptions,
    output: &mut Output<'_>,
) -> Result<Status> {
    let cache = Config::http_cache_path()
        .map(ResponseCache::new)
        .inspect_err(|error| log::warn!("no response cache: {error}"))
        .ok();
    let client = HttpClient::new(config.online, cache)?;
    match client.prune_cache() {
        Ok(0) => {}
        Ok(count) => log::info!("{count} old cached answers deleted"),
        Err(error) => log::warn!("cannot prune the response cache: {error}"),
    }
    let mut sources = Online {
        client,
        keys: &config.api_keys,
        runtime: Runtime::new()?,
    };
    fetch_metadata(library, ids, options, &mut sources, output)
}

/// Fetches the metadata of each book from `sources`, one after the other,
/// and applies the certain matches. Text is printed book by book; JSON at
/// the end. A failed book makes the status a partial failure.
///
/// # Errors
///
/// Output errors.
pub fn fetch_metadata(
    library: &mut Library,
    ids: &[BookId],
    options: FetchOptions,
    sources: &mut dyn Sources,
    output: &mut Output<'_>,
) -> Result<Status> {
    let mut reports = Vec::with_capacity(ids.len());
    for (done, &id) in ids.iter().enumerate() {
        if output.progress {
            show_progress(&format!("Fetching metadata {}/{}", done + 1, ids.len()));
        }
        let report = fetch_one(library, id, options, sources);
        output.end_progress()?;
        if !options.json {
            write_report(&report, options.dry_run, output)?;
        }
        reports.push(report);
    }
    if options.json {
        let list = Json::Array(
            reports
                .iter()
                .map(|report| report_json(report, options.dry_run))
                .collect(),
        );
        writeln!(output.out, "{list}")?;
    } else if reports.is_empty() {
        writeln!(output.out, "No book.")?;
    } else {
        writeln!(output.out, "{}", summary(&reports, options.dry_run))?;
        for (warning, count) in warnings(&reports) {
            writeln!(
                output.err,
                "Warning: {warning} ({count} {})",
                plural(count, "book")
            )?;
        }
    }
    Ok(if reports.iter().any(Report::failed) {
        Status::PartialFailure
    } else {
        Status::Success
    })
}

fn fetch_one(
    library: &mut Library,
    id: BookId,
    options: FetchOptions,
    sources: &mut dyn Sources,
) -> Report {
    let book = match library.book(id) {
        Ok(book) => book,
        Err(error) => {
            return Report {
                id,
                title: String::new(),
                outcome: Outcome::Failed(error.to_string()),
                warnings: Vec::new(),
            };
        }
    };
    let title = book
        .metadata
        .title
        .clone()
        .or_else(|| book.metadata.series.clone())
        .unwrap_or_else(|| "Untitled".to_owned());
    let report = |outcome, warnings| Report {
        id,
        title: title.clone(),
        outcome,
        warnings,
    };
    let fetch = BookFetch::new(&book);
    if !fetch.can_search() {
        return report(Outcome::NothingToSearch, Vec::new());
    }
    let found = sources.lookup(&fetch.target);
    let mut warnings: Vec<String> = found.failures.iter().map(ToString::to_string).collect();
    match fetch.decide(&found) {
        FetchDecision::Apply(certain) => {
            let outcome = apply(library, &book, &certain, options, sources, &mut warnings);
            report(outcome, warnings)
        }
        FetchDecision::Unsure(ranked) => {
            let best = ranked.iter().take(SHOWN).cloned().collect();
            report(Outcome::Unsure(best), warnings)
        }
        FetchDecision::NotFound => report(Outcome::NotFound, warnings),
        FetchDecision::Failed(_) => report(Outcome::Failed(warnings.join("; ")), Vec::new()),
    }
}

/// Merges the match into the book (locked fields kept), with its cover when
/// the book has none ([`Library::apply_match`]), or only compares with
/// `--dry-run`; writes the EPUB with `--write`. A cover that cannot be added
/// is a warning.
fn apply(
    library: &mut Library,
    book: &Book,
    certain: &CertainMatch<'_>,
    options: FetchOptions,
    sources: &mut dyn Sources,
    warnings: &mut Vec<String>,
) -> Outcome {
    let provider = certain.chosen.candidate.provider;
    let (changed, cover) = if options.dry_run {
        let changed = merge_incoming(&book.metadata, &certain.metadata, book.locked).1;
        (changed, certain.cover.is_some())
    } else {
        let mut cover_warning = |candidate: &Candidate, error: &exlibrust_core::Error| {
            warnings.push(format!("cover from {}: {error}", candidate.provider));
        };
        let image = certain
            .cover
            .and_then(|candidate| match download_cover(candidate, sources) {
                Ok(cover) => Some(cover),
                Err(error) => {
                    cover_warning(candidate, &error);
                    None
                }
            });
        let data = image.as_ref().map(|cover| cover.data.as_slice());
        let applied =
            match library.apply_match(book.id, &certain.metadata, data, options.thumbnail_height) {
                Ok(applied) => applied,
                Err(error) => return Outcome::Failed(error.to_string()),
            };
        if let (Some(candidate), Some(Err(error))) = (certain.cover, &applied.cover) {
            cover_warning(candidate, error);
        }
        (applied.changed, applied.cover_added())
    };
    if changed.is_empty() && !cover {
        return Outcome::Unchanged { provider };
    }
    let has_epub = book
        .files
        .iter()
        .any(|file| file.format == BookFormat::Epub);
    let written =
        (options.write && !options.dry_run && has_epub && !changed.is_empty()).then(|| {
            library
                .write_metadata_to_file(book.id, options.limits)
                .map_err(|error| error.to_string())
        });
    Outcome::Updated {
        provider,
        changed,
        cover,
        written,
    }
}

/// Downloads the cover of `candidate`.
fn download_cover(
    candidate: &Candidate,
    sources: &mut dyn Sources,
) -> exlibrust_core::Result<Cover> {
    sources
        .cover(candidate)?
        .ok_or_else(|| exlibrust_core::Error::Provider {
            provider: candidate.provider,
            message: "no cover".to_owned(),
        })
}

/// Names of `fields`, then `cover` when one is added.
fn field_names(fields: FieldSet, cover: bool) -> Vec<&'static str> {
    let mut names: Vec<&'static str> = FIELD_NAMES
        .iter()
        .filter(|(field, _)| fields.contains(*field))
        .map(|(_, name)| *name)
        .collect();
    if cover {
        names.push("cover");
    }
    names
}

fn write_report(report: &Report, dry_run: bool, output: &mut Output<'_>) -> Result<()> {
    let book = format!("“{}” (ID {})", report.title, report.id);
    let out = &mut *output.out;
    match &report.outcome {
        Outcome::Updated {
            provider,
            changed,
            cover,
            written,
        } => {
            let verb = if dry_run { "Would update" } else { "Updated" };
            writeln!(
                out,
                "{verb} {book} from {}: {}",
                provider_name(provider),
                field_names(*changed, *cover).join(", ")
            )?;
            match written {
                Some(Ok(path)) => writeln!(out, "  written into {}", path.display())?,
                Some(Err(error)) => writeln!(output.err, "Failed to write {book}: {error}")?,
                None => {}
            }
        }
        Outcome::Unchanged { provider } => {
            writeln!(out, "{book} is up to date ({})", provider_name(provider))?
        }
        Outcome::Unsure(best) => {
            writeln!(out, "No certain match for {book}; best candidates:")?;
            for scored in best {
                writeln!(out, "  {}", candidate_text(scored))?;
            }
        }
        Outcome::NotFound => writeln!(out, "Nothing found for {book}")?,
        Outcome::NothingToSearch => writeln!(
            out,
            "Nothing to search for {book}: no ISBN, title or series"
        )?,
        Outcome::Failed(error) if report.title.is_empty() => {
            writeln!(output.err, "Failed book {}: {error}", report.id)?;
        }
        Outcome::Failed(error) => writeln!(output.err, "Failed {book}: {error}")?,
    }
    Ok(())
}

/// `72% Berserk (1989), Kentaro Miura — AniList`.
fn candidate_text(scored: &Scored) -> String {
    let metadata = &scored.candidate.metadata;
    let mut text = format!(
        "{:>3}% {}",
        (scored.score.total * 100.0).round(),
        candidate_title(scored)
    );
    if let Some(year) = metadata.year {
        text.push_str(&format!(" ({year})"));
    }
    if !metadata.authors.is_empty() {
        text.push_str(", ");
        text.push_str(&metadata.authors.join(", "));
    }
    text.push_str(" — ");
    text.push_str(provider_name(scored.candidate.provider));
    text
}

fn candidate_title(scored: &Scored) -> &str {
    let metadata = &scored.candidate.metadata;
    metadata
        .title
        .as_deref()
        .or(metadata.series.as_deref())
        .unwrap_or("Untitled")
}

/// `Updated 2 books, 1 up to date, 1 without a certain match…`.
fn summary(reports: &[Report], dry_run: bool) -> String {
    let count = |wanted: fn(&Outcome) -> bool| {
        reports
            .iter()
            .filter(|report| wanted(&report.outcome))
            .count()
    };
    let updated = count(|outcome| matches!(outcome, Outcome::Updated { .. }));
    let verb = if dry_run { "Would update" } else { "Updated" };
    let mut parts = vec![format!("{verb} {updated} {}", plural(updated, "book"))];
    let others = [
        (
            count(|outcome| matches!(outcome, Outcome::Unchanged { .. })),
            "up to date",
        ),
        (
            count(|outcome| matches!(outcome, Outcome::Unsure(_))),
            "without a certain match (choose with f in exlibrust)",
        ),
        (
            count(|outcome| matches!(outcome, Outcome::NotFound | Outcome::NothingToSearch)),
            "not found",
        ),
        (
            reports.iter().filter(|report| report.failed()).count(),
            "failed",
        ),
    ];
    parts.extend(
        others
            .into_iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, what)| format!("{count} {what}")),
    );
    format!("{}.", parts.join(", "))
}

/// Distinct provider failures, with the number of books they hit.
fn warnings(reports: &[Report]) -> BTreeMap<&str, usize> {
    let mut counts = BTreeMap::new();
    for warning in reports.iter().flat_map(|report| &report.warnings) {
        *counts.entry(warning.as_str()).or_insert(0) += 1;
    }
    counts
}

fn report_json(report: &Report, dry_run: bool) -> Json {
    let mut provider = None;
    let mut changed = Vec::new();
    let mut written = None;
    let mut error = None;
    let mut candidates = Vec::new();
    let outcome = match &report.outcome {
        Outcome::Updated {
            provider: from,
            changed: fields,
            cover: added,
            written: file,
        } => {
            provider = Some(*from);
            changed = field_names(*fields, *added);
            match file {
                Some(Ok(path)) => written = Some(path.display().to_string()),
                Some(Err(message)) => error = Some(message.clone()),
                None => {}
            }
            if dry_run { "would_update" } else { "updated" }
        }
        Outcome::Unchanged { provider: from } => {
            provider = Some(*from);
            "unchanged"
        }
        Outcome::Unsure(best) => {
            candidates = best.iter().map(candidate_json).collect();
            "unsure"
        }
        Outcome::NotFound => "not_found",
        Outcome::NothingToSearch => "nothing_to_search",
        Outcome::Failed(message) => {
            error = Some(message.clone());
            "failed"
        }
    };
    Json::Object(vec![
        ("id", report.id.0.into()),
        ("title", report.title.clone().into()),
        ("outcome", outcome.into()),
        ("provider", provider.into()),
        ("changed", changed.into()),
        ("written", written.into()),
        ("error", error.into()),
        ("candidates", Json::Array(candidates)),
        ("warnings", report.warnings.clone().into()),
    ])
}

fn candidate_json(scored: &Scored) -> Json {
    let candidate = &scored.candidate;
    let metadata = &candidate.metadata;
    // Two decimals: 0.72, not 0.7200000286102295.
    let score = (f64::from(scored.score.total) * 100.0).round() / 100.0;
    Json::Object(vec![
        ("provider", candidate.provider.into()),
        ("provider_id", candidate.provider_id.clone().into()),
        ("title", metadata.title.clone().into()),
        ("series", metadata.series.clone().into()),
        ("authors", metadata.authors.clone().into()),
        ("year", metadata.year.map(i64::from).into()),
        ("score", Json::Float(score)),
    ])
}
