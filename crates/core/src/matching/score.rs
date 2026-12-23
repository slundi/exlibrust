//! Candidate scores, ranking, and the automatic choice of a match.

use super::{
    MatchTarget,
    normalise::{authors_similarity, main_title, normalise_title, similarity},
    volume::{find_volume, strip_volume},
};
use crate::Candidate;

/// Least score for [`auto_pick`] to choose a candidate.
pub const AUTO_APPLY: f32 = 0.85;
/// A different book scoring this close to the best one makes the choice
/// ambiguous.
const MARGIN: f32 = 0.1;
/// Least title similarity, and author similarity, of a certain match.
const SURE_TITLE: f32 = 0.9;
const SURE_AUTHORS: f32 = 0.75;
/// Least author similarity of two candidates describing the same book
/// (Frank and Brian Herbert, at 0.5, are not the same author).
const SAME_AUTHORS: f32 = 0.75;
const WEIGHT_TITLE: f32 = 0.6;
const WEIGHT_AUTHORS: f32 = 0.3;
const WEIGHT_YEAR: f32 = 0.1;
/// Factor applied when the volume numbers differ.
const OTHER_VOLUME: f32 = 0.5;

/// How well a candidate matches the target, and why.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Score {
    /// Overall score from 0 to 1: 1 for the same ISBN, otherwise the
    /// weighted title (0.6), authors (0.3) and year (0.1) similarities of
    /// the known ones, halved when the volume differs.
    pub total: f32,
    /// Both have an ISBN: whether it is the same.
    pub isbn: Option<bool>,
    /// Title similarity from 0 to 1 (subtitle, volume number and leading
    /// article left out).
    pub title: f32,
    /// Best similarity between the authors, when both have some.
    pub authors: Option<f32>,
    /// Year closeness (1 the same, 0.5 a year apart, else 0), when both have
    /// one and the candidate is not a series.
    pub year: Option<f32>,
    /// Both have a volume number: whether it is the same.
    pub volume: Option<bool>,
}

impl Score {
    /// Whether the evidence is enough to apply the match without asking:
    /// the same ISBN, or a close title with matching authors and no
    /// conflicting ISBN or volume.
    #[must_use]
    pub fn is_certain(&self) -> bool {
        self.isbn == Some(true)
            || (self.isbn.is_none()
                && self.volume != Some(false)
                && self.title >= SURE_TITLE
                && self.authors.is_some_and(|authors| authors >= SURE_AUTHORS))
    }
}

/// A candidate with its score.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Scored {
    /// The candidate.
    pub candidate: Candidate,
    /// How well it matches.
    pub score: Score,
    /// Its position among the candidates given to [`rank`], which come in
    /// provider priority order.
    pub priority: usize,
}

/// Scores `candidate` against `target`.
///
/// # Examples
///
/// ```
/// use exlibrust_core::{BookMetadata, Candidate, MediaKind, matching::{MatchTarget, score}};
///
/// let local = BookMetadata {
///     title: Some("Dune".into()),
///     authors: vec!["Herbert, Frank".into()],
///     ..Default::default()
/// };
/// let target = MatchTarget::new(local, MediaKind::Book, None);
/// let candidate = Candidate {
///     provider: "openlibrary",
///     provider_id: "/works/OL893414W".into(),
///     metadata: BookMetadata {
///         title: Some("Dune: Deluxe Edition".into()),
///         authors: vec!["Frank Herbert".into()],
///         ..Default::default()
///     },
///     cover_url: None,
/// };
/// let score = score(&target, &candidate);
/// assert_eq!(score.total, 1.0);
/// assert!(score.is_certain());
/// ```
#[must_use]
pub fn score(target: &MatchTarget, candidate: &Candidate) -> Score {
    let local = &target.metadata;
    let remote = &candidate.metadata;
    let isbn = match (&local.isbn, &remote.isbn) {
        (Some(local), Some(remote)) => Some(local == remote),
        _ => None,
    };
    let title = title_similarity(target, candidate);
    let authors = authors_similarity(&local.authors, &remote.authors);
    let year = match (local.year, remote.year) {
        (Some(local), Some(remote)) if !candidate.describes_series() => {
            Some(match local.abs_diff(remote) {
                0 => 1.0,
                1 => 0.5,
                _ => 0.0,
            })
        }
        _ => None,
    };
    let volume = match (target.volume, candidate_volume(candidate)) {
        (Some(local), Some(remote)) => Some(local == remote),
        _ => None,
    };
    let total = if isbn == Some(true) {
        1.0
    } else {
        let mut sum = WEIGHT_TITLE * title;
        let mut weights = WEIGHT_TITLE;
        for (value, weight) in [(authors, WEIGHT_AUTHORS), (year, WEIGHT_YEAR)] {
            if let Some(value) = value {
                sum += weight * value;
                weights += weight;
            }
        }
        let total = sum / weights;
        if volume == Some(false) {
            total * OTHER_VOLUME
        } else {
            total
        }
    };
    Score {
        total,
        isbn,
        title,
        authors,
        year,
        volume,
    }
}

/// Scores the `candidates`, given in provider priority order, and sorts
/// them best first; equal scores keep their order.
#[must_use]
pub fn rank(target: &MatchTarget, candidates: impl IntoIterator<Item = Candidate>) -> Vec<Scored> {
    let mut ranked: Vec<Scored> = candidates
        .into_iter()
        .enumerate()
        .map(|(priority, candidate)| Scored {
            score: score(target, &candidate),
            candidate,
            priority,
        })
        .collect();
    ranked.sort_by(|left, right| right.score.total.total_cmp(&left.score.total));
    ranked
}

/// The best of the `ranked` candidates when it can be applied without
/// asking: its score reaches [`AUTO_APPLY`], the evidence is certain
/// ([`Score::is_certain`]), and no different book scores within 0.1 of it
/// (the same book from several providers is no rival).
#[must_use]
pub fn auto_pick<'a>(target: &MatchTarget, ranked: &'a [Scored]) -> Option<&'a Scored> {
    let (best, others) = ranked.split_first()?;
    if best.score.total < AUTO_APPLY || !best.score.is_certain() {
        return None;
    }
    let rival = others.iter().any(|other| {
        other.score.total >= best.score.total - MARGIN
            && !agree(target, &best.candidate, &other.candidate)
    });
    (!rival).then_some(best)
}

/// Whether two candidates describe the same book: the same ISBN, or the
/// same title with matching authors (when both have some) and the same
/// volume. Two ISBNs that differ are two editions of what may still be the
/// same book.
pub(super) fn agree(target: &MatchTarget, left: &Candidate, right: &Candidate) -> bool {
    if let (Some(left), Some(right)) = (&left.metadata.isbn, &right.metadata.isbn)
        && left == right
    {
        return true;
    }
    let same_title = match (title_key(left), title_key(right)) {
        (Some(left), Some(right)) => left == right,
        _ => false,
    };
    let same_authors = authors_similarity(&left.metadata.authors, &right.metadata.authors)
        .is_none_or(|similarity| similarity >= SAME_AUTHORS);
    let same_volume = match (candidate_volume(left), candidate_volume(right)) {
        (Some(left), Some(right)) => left == right,
        // A series cannot confirm which volume the other one is: it must
        // be the target's.
        (Some(volume), None) if right.describes_series() => target.volume == Some(volume),
        (None, Some(volume)) if left.describes_series() => target.volume == Some(volume),
        // A book without number (an edition without its series position).
        (Some(volume), None) | (None, Some(volume)) => {
            target.volume.is_none_or(|target| target == volume)
        }
        (None, None) => true,
    };
    same_title && same_authors && same_volume
}

/// The volume number of a candidate: none for a series, otherwise its
/// position in the series or the number in its title.
pub(super) fn candidate_volume(candidate: &Candidate) -> Option<f32> {
    if candidate.describes_series() {
        return None;
    }
    let metadata = &candidate.metadata;
    metadata.series_index.or_else(|| {
        metadata
            .title
            .as_deref()
            .and_then(find_volume)
            .map(|found| found.number)
    })
}

/// The title of a candidate reduced to compare it with other candidates:
/// the series name of a series, else the main title without volume number.
fn title_key(candidate: &Candidate) -> Option<String> {
    let metadata = &candidate.metadata;
    let name = if candidate.describes_series() {
        metadata.series.as_deref().or(metadata.title.as_deref())
    } else {
        metadata.title.as_deref()
    }?;
    let stripped = strip_volume(name);
    let key = normalise_title(main_title(stripped.as_deref().unwrap_or(name)));
    (!key.is_empty()).then_some(key)
}

/// Best similarity between the forms of the local title (the series name
/// too when the candidate is a series, or when there is no title) and the
/// forms of the candidate's.
fn title_similarity(target: &MatchTarget, candidate: &Candidate) -> f32 {
    let local = &target.metadata;
    let remote = &candidate.metadata;
    let mut local_names: Vec<&str> = local.title.as_deref().into_iter().collect();
    if candidate.describes_series() || local.title.is_none() {
        local_names.extend(local.series.as_deref());
    }
    let remote_names: Vec<&str> = if candidate.describes_series() {
        remote.series.as_deref().or(remote.title.as_deref())
    } else {
        remote.title.as_deref()
    }
    .into_iter()
    .collect();
    let local_forms = forms(&local_names);
    let remote_forms = forms(&remote_names);
    local_forms
        .iter()
        .flat_map(|left| {
            remote_forms
                .iter()
                .map(move |right| similarity(left, right))
        })
        .fold(0.0, f32::max)
}

/// Normalised forms of titles: whole, without subtitle, without volume
/// number, and both; blanks left out.
fn forms(names: &[&str]) -> Vec<String> {
    let mut forms: Vec<String> = Vec::new();
    for name in names {
        let stripped = strip_volume(name);
        let variants = [
            Some(*name),
            Some(main_title(name)),
            stripped.as_deref(),
            stripped.as_deref().map(main_title),
        ];
        for variant in variants.into_iter().flatten() {
            let form = normalise_title(variant);
            if !form.is_empty() && !forms.contains(&form) {
                forms.push(form);
            }
        }
    }
    forms
}
