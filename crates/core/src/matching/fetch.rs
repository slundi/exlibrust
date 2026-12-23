//! Filling a library book from certain matches only: what to search, and
//! what to do with the answers (apply, leave for the user, nothing found,
//! every provider failed).
//!
//! The steps, the same in every front-end (each runs them on its own
//! threads: the providers are async, the catalogue is not):
//!
//! 1. [`BookFetch::new`] from the [`Library::book`](crate::Library::book);
//! 2. [`lookup`](super::lookup) with [`BookFetch::target`], unless
//!    [`BookFetch::can_search`] says there is nothing to search;
//! 3. [`BookFetch::decide`];
//! 4. for [`FetchDecision::Apply`], download the
//!    [`cover`](CertainMatch::cover) when there is one
//!    ([`Provider::cover_of`](crate::Provider::cover_of)), then
//!    [`Library::apply_match`](crate::Library::apply_match).

use super::{CertainMatch, Lookup, MatchTarget, Scored};
use crate::{Book, BookId, Error};

/// A library book to fill from a certain match.
///
/// # Examples
///
/// ```
/// use exlibrust_core::{Book, BookId, BookMetadata, FieldSet, MediaKind};
/// use exlibrust_core::matching::{BookFetch, FetchDecision, Lookup};
///
/// let book = Book {
///     id: BookId(1),
///     metadata: BookMetadata { title: Some("Dune".into()), ..Default::default() },
///     media_kind: MediaKind::Book,
///     files: Vec::new(),
///     locked: FieldSet::EMPTY,
///     has_cover: false,
///     added_at: 0,
///     updated_at: 0,
/// };
/// let fetch = BookFetch::new(&book);
/// assert!(fetch.can_search());
/// // No provider found anything.
/// assert!(matches!(fetch.decide(&Lookup::default()), FetchDecision::NotFound));
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct BookFetch {
    /// The book.
    pub id: BookId,
    /// What is matched against the candidates.
    pub target: MatchTarget,
    /// The book has a cover thumbnail: a match brings no cover then (a
    /// comic's first page is its real cover).
    pub has_cover: bool,
}

/// What [`BookFetch::decide`] makes of the providers' answers.
#[derive(Debug)]
// Made once per book and matched at once: boxing the match would cost an
// allocation for nothing.
#[allow(clippy::large_enum_variant)]
pub enum FetchDecision<'lookup> {
    /// A certain match, to apply without asking. Its
    /// [`cover`](CertainMatch::cover) is only set when the book has none.
    Apply(CertainMatch<'lookup>),
    /// Candidates, none certain: left for the user to choose, best first.
    Unsure(&'lookup [Scored]),
    /// No candidate, and every provider answered.
    NotFound,
    /// No candidate, and some providers failed (network, quota, key…):
    /// their errors, in provider order.
    Failed(&'lookup [Error]),
}

impl BookFetch {
    /// The fetch of `book`: its [`MatchTarget::from_book`] and whether it
    /// has a cover.
    #[must_use]
    pub fn new(book: &Book) -> Self {
        Self {
            id: book.id,
            target: MatchTarget::from_book(book),
            has_cover: book.has_cover,
        }
    }

    /// Whether the book has an ISBN, title or series to search with; the
    /// providers need not be asked otherwise.
    #[must_use]
    pub fn can_search(&self) -> bool {
        self.target.search_query().is_some()
    }

    /// What to do with what the providers answered for
    /// [`target`](Self::target): apply the certain match (with a cover only
    /// when the book has none), leave the candidates to the user, or report
    /// that nothing was found or that the providers failed. Failures next
    /// to candidates are not fatal: they stay in [`Lookup::failures`].
    #[must_use]
    pub fn decide<'lookup>(&self, found: &'lookup Lookup) -> FetchDecision<'lookup> {
        if let Some(mut certain) = found.certain(&self.target) {
            if self.has_cover {
                certain.cover = None;
            }
            return FetchDecision::Apply(certain);
        }
        match (found.ranked.is_empty(), found.failures.is_empty()) {
            (false, _) => FetchDecision::Unsure(&found.ranked),
            (true, true) => FetchDecision::NotFound,
            (true, false) => FetchDecision::Failed(&found.failures),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        BookMetadata, Candidate, FieldSet, Isbn, MediaKind, matching::rank, provider::SearchQuery,
    };

    fn book(has_cover: bool) -> Book {
        Book {
            id: BookId(7),
            metadata: BookMetadata {
                title: Some("Dune".into()),
                authors: vec!["Frank Herbert".into()],
                isbn: Some(Isbn::parse("9780441172719").unwrap()),
                ..Default::default()
            },
            media_kind: MediaKind::Book,
            files: Vec::new(),
            locked: FieldSet::EMPTY,
            has_cover,
            added_at: 0,
            updated_at: 0,
        }
    }

    fn candidate(isbn: &str, title: &str, cover: bool) -> Candidate {
        Candidate {
            provider: "openlibrary",
            provider_id: title.into(),
            metadata: BookMetadata {
                title: Some(title.into()),
                authors: vec!["Frank Herbert".into()],
                isbn: Some(Isbn::parse(isbn).unwrap()),
                publisher: Some("Ace".into()),
                ..Default::default()
            },
            cover_url: cover.then(|| "https://covers.example/1.jpg".into()),
        }
    }

    fn lookup(fetch: &BookFetch, candidates: Vec<Candidate>, failures: Vec<Error>) -> Lookup {
        Lookup {
            ranked: rank(&fetch.target, candidates),
            failures,
        }
    }

    fn failure() -> Error {
        Error::Provider {
            provider: "google_books",
            message: "quota".into(),
        }
    }

    #[test]
    fn test_new_takes_the_target_and_cover_of_the_book() {
        let fetch = BookFetch::new(&book(true));
        assert_eq!(fetch.id, BookId(7));
        assert!(fetch.has_cover);
        assert!(fetch.can_search());
        assert!(matches!(
            fetch.target.search_query(),
            Some(SearchQuery::Isbn(_))
        ));
    }

    #[test]
    fn test_can_search_is_false_without_isbn_title_or_series() {
        let mut empty = book(false);
        empty.metadata = BookMetadata::default();
        assert!(!BookFetch::new(&empty).can_search());
    }

    #[test]
    fn test_decide_applies_a_certain_match_with_its_cover() {
        let fetch = BookFetch::new(&book(false));
        let found = lookup(
            &fetch,
            vec![candidate("9780441172719", "Dune", true)],
            vec![failure()],
        );
        let FetchDecision::Apply(certain) = fetch.decide(&found) else {
            panic!("certain: same ISBN");
        };
        assert_eq!(certain.metadata.publisher.as_deref(), Some("Ace"));
        assert!(certain.cover.is_some());
        assert_eq!(found.failures.len(), 1, "failures next to a match stay");
    }

    #[test]
    fn test_decide_brings_no_cover_to_a_book_that_has_one() {
        let fetch = BookFetch::new(&book(true));
        let found = lookup(
            &fetch,
            vec![candidate("9780441172719", "Dune", true)],
            Vec::new(),
        );
        let FetchDecision::Apply(certain) = fetch.decide(&found) else {
            panic!("certain: same ISBN");
        };
        assert!(certain.cover.is_none());
    }

    #[test]
    fn test_decide_leaves_uncertain_candidates_to_the_user() {
        let fetch = BookFetch::new(&book(false));
        // Another ISBN: not the same edition, so not certain.
        let found = lookup(
            &fetch,
            vec![candidate("9780306406157", "Dune Messiah", false)],
            Vec::new(),
        );
        let FetchDecision::Unsure(ranked) = fetch.decide(&found) else {
            panic!("a conflicting ISBN is not certain");
        };
        assert_eq!(ranked.len(), 1);
    }

    #[test]
    fn test_decide_tells_not_found_from_failed() {
        let fetch = BookFetch::new(&book(false));
        assert!(matches!(
            fetch.decide(&Lookup::default()),
            FetchDecision::NotFound
        ));
        let failed = lookup(&fetch, Vec::new(), vec![failure()]);
        let FetchDecision::Failed(errors) = fetch.decide(&failed) else {
            panic!("every provider failed");
        };
        assert_eq!(errors.len(), 1);
    }
}
