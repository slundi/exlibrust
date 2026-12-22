//! [`combine`]: the metadata to apply once a candidate is chosen, and
//! [`cover_source`]: the candidate whose cover goes with it.

use super::{MatchTarget, Scored, plain_synopsis, score::agree};
use crate::{BookMetadata, Candidate};

/// The metadata to apply for the `chosen` candidate (one of `ranked`): its
/// own, its gaps filled ([`BookMetadata::fill_missing_from`]) from the other
/// candidates that describe the same book, in provider priority order.
///
/// A series candidate brings no title (the local one names the volume) and
/// takes the target's volume number as position in the series. The ISBN is
/// left out when the target has one: the file's is more reliable than a
/// match by title. The synopsis is turned into plain text
/// ([`plain_synopsis`]).
///
/// Apply the result with
/// [`Library::merge_metadata`](crate::Library::merge_metadata), which leaves
/// the locked fields alone.
///
/// # Examples
///
/// ```
/// use exlibrust_core::{BookMetadata, Candidate, MediaKind};
/// use exlibrust_core::matching::{MatchTarget, combine, rank};
///
/// let local = BookMetadata { title: Some("Berserk T03".into()), ..Default::default() };
/// let target = MatchTarget::new(local, MediaKind::Manga, None);
/// let candidate = |provider, synopsis: Option<&str>| Candidate {
///     provider,
///     provider_id: "2".into(),
///     metadata: BookMetadata {
///         title: Some("Berserk".into()),
///         series: Some("Berserk".into()),
///         synopsis: synopsis.map(str::to_owned),
///         ..Default::default()
///     },
///     cover_url: None,
/// };
/// let ranked = rank(&target, [candidate("anilist", None), candidate("jikan", Some("Guts…"))]);
/// let merged = combine(&target, &ranked, &ranked[0]);
/// assert_eq!(merged.title, None);
/// assert_eq!(merged.series.as_deref(), Some("Berserk"));
/// assert_eq!(merged.series_index, Some(3.0));
/// assert_eq!(merged.synopsis.as_deref(), Some("Guts…"));
/// ```
#[must_use]
pub fn combine(target: &MatchTarget, ranked: &[Scored], chosen: &Scored) -> BookMetadata {
    let mut merged = own_metadata(target, &chosen.candidate);
    for other in agreeing(target, ranked, chosen) {
        merged.fill_missing_from(own_metadata(target, &other.candidate));
    }
    if target.metadata.isbn.is_some() {
        merged.isbn = None;
    }
    merged.synopsis = merged.synopsis.as_deref().and_then(plain_synopsis);
    merged
}

/// The candidate whose cover goes with the `chosen` one (one of `ranked`):
/// itself when it has a cover, otherwise the first of the candidates that
/// describe the same book, in provider priority order, that has one.
///
/// # Examples
///
/// ```
/// use exlibrust_core::{BookMetadata, Candidate, MediaKind};
/// use exlibrust_core::matching::{MatchTarget, cover_source, rank};
///
/// let local = BookMetadata { title: Some("Berserk".into()), ..Default::default() };
/// let target = MatchTarget::new(local, MediaKind::Manga, None);
/// let candidate = |provider, cover_url: Option<&str>| Candidate {
///     provider,
///     provider_id: "2".into(),
///     metadata: BookMetadata { series: Some("Berserk".into()), ..Default::default() },
///     cover_url: cover_url.map(str::to_owned),
/// };
/// let ranked = rank(&target, [candidate("anilist", None), candidate("jikan", Some("https://…"))]);
/// let source = cover_source(&target, &ranked, &ranked[0]).unwrap();
/// assert_eq!(source.provider, "jikan");
/// ```
#[must_use]
pub fn cover_source<'ranked>(
    target: &MatchTarget,
    ranked: &'ranked [Scored],
    chosen: &'ranked Scored,
) -> Option<&'ranked Candidate> {
    std::iter::once(chosen)
        .chain(agreeing(target, ranked, chosen))
        .map(|scored| &scored.candidate)
        .find(|candidate| candidate.cover_url.is_some())
}

/// The other candidates of `ranked` that describe the same book as
/// `chosen`, in provider priority order.
fn agreeing<'ranked>(
    target: &MatchTarget,
    ranked: &'ranked [Scored],
    chosen: &Scored,
) -> Vec<&'ranked Scored> {
    let mut others: Vec<&Scored> = ranked
        .iter()
        .filter(|other| !std::ptr::eq(*other, chosen))
        .filter(|other| agree(target, &chosen.candidate, &other.candidate))
        .collect();
    others.sort_by_key(|other| other.priority);
    others
}

/// What one candidate brings: a series gives no title and the target's
/// volume number as its position.
fn own_metadata(target: &MatchTarget, candidate: &Candidate) -> BookMetadata {
    let mut metadata = candidate.metadata.clone();
    if candidate.describes_series() {
        metadata.title = None;
        metadata.year = None;
        if metadata.series.is_some() {
            metadata.series_index = metadata.series_index.or(target.volume);
        }
    }
    metadata
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Isbn, MediaKind, matching::rank};

    fn candidate(provider: &'static str, metadata: BookMetadata) -> Candidate {
        Candidate {
            provider,
            provider_id: "1".into(),
            metadata,
            cover_url: None,
        }
    }

    fn book(title: &str, synopsis: Option<&str>, publisher: Option<&str>) -> BookMetadata {
        BookMetadata {
            title: Some(title.into()),
            authors: vec!["Frank Herbert".into()],
            synopsis: synopsis.map(str::to_owned),
            publisher: publisher.map(str::to_owned),
            ..BookMetadata::default()
        }
    }

    #[test]
    fn test_combine_fills_gaps_in_priority_order() {
        let target = MatchTarget::new(book("Dune", None, None), MediaKind::Book, None);
        let ranked = rank(
            &target,
            [
                candidate("openlibrary", book("Dune", None, None)),
                candidate("googlebooks", book("Dune", Some("Arrakis"), Some("Ace"))),
                candidate("other", book("Dune", Some("Later"), Some("Later"))),
                candidate("other", book("Children of Dune", Some("No"), None)),
            ],
        );
        let chosen = ranked
            .iter()
            .find(|scored| scored.candidate.provider == "openlibrary")
            .unwrap();
        let merged = combine(&target, &ranked, chosen);
        assert_eq!(merged.title.as_deref(), Some("Dune"));
        assert_eq!(merged.synopsis.as_deref(), Some("Arrakis"));
        assert_eq!(merged.publisher.as_deref(), Some("Ace"));
    }

    #[test]
    fn test_combine_keeps_the_target_isbn() {
        let isbn = Isbn::parse("9780441172719").unwrap();
        let other = Isbn::parse("9780340839935").unwrap();
        let mut local = book("Dune", None, None);
        local.isbn = Some(isbn);
        let target = MatchTarget::new(local, MediaKind::Book, None);
        let mut remote = book("Dune", None, None);
        remote.isbn = Some(other.clone());
        let ranked = rank(&target, [candidate("googlebooks", remote.clone())]);
        assert_eq!(combine(&target, &ranked, &ranked[0]).isbn, None);

        let untagged = MatchTarget::new(book("Dune", None, None), MediaKind::Book, None);
        let ranked = rank(&untagged, [candidate("googlebooks", remote)]);
        assert_eq!(combine(&untagged, &ranked, &ranked[0]).isbn, Some(other));
    }

    #[test]
    fn test_series_candidates_bring_no_title_or_year() {
        let local = BookMetadata {
            title: Some("Berserk v05".into()),
            ..BookMetadata::default()
        };
        let target = MatchTarget::new(local, MediaKind::Manga, None);
        let series = BookMetadata {
            title: Some("Berserk".into()),
            series: Some("Berserk".into()),
            year: Some(1989),
            ..BookMetadata::default()
        };
        let volume = BookMetadata {
            title: Some("Berserk, Vol. 5".into()),
            year: Some(2004),
            publisher: Some("Dark Horse".into()),
            ..BookMetadata::default()
        };
        let other_volume = BookMetadata {
            title: Some("Berserk, Vol. 6".into()),
            publisher: Some("Wrong".into()),
            ..BookMetadata::default()
        };
        let ranked = rank(
            &target,
            [
                candidate("anilist", series),
                candidate("googlebooks", other_volume),
                candidate("googlebooks", volume),
            ],
        );
        let chosen = ranked
            .iter()
            .find(|scored| scored.candidate.provider == "anilist")
            .unwrap();
        let merged = combine(&target, &ranked, chosen);
        assert_eq!(merged.series.as_deref(), Some("Berserk"));
        assert_eq!(merged.series_index, Some(5.0));
        assert_eq!(merged.title.as_deref(), Some("Berserk, Vol. 5"));
        assert_eq!(merged.year, Some(2004));
        assert_eq!(merged.publisher.as_deref(), Some("Dark Horse"));
    }
}
