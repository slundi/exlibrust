//! Online metadata sources (OpenLibrary, Google Books, Comic Vine, AniList,
//! MangaDex, Jikan) and the traits they implement.
//!
//! The traits use native `async fn` in traits (no `async-trait` crate). They
//! are not object-safe, so the set of built-in providers is dispatched through
//! the [`Provider`] enum rather than `Box<dyn SearchProvider>`;
//! [`Provider::for_kind`] picks the ones suited to a [`MediaKind`].
//!
//! Every provider goes through the shared [`HttpClient`](crate::HttpClient)
//! (rate limits, retries, cache), so it needs a tokio runtime.

mod anilist;
mod comic_vine;
mod common;
mod dispatch;
mod google_books;
mod jikan;
mod mangadex;
mod openlibrary;

use std::{fmt, future::Future};

pub use anilist::AniList;
pub use comic_vine::ComicVine;
pub use dispatch::Provider;
pub use google_books::GoogleBooks;
pub use jikan::Jikan;
pub use mangadex::MangaDex;
pub use openlibrary::OpenLibrary;

use crate::{BookMetadata, Cover, Isbn, MediaKind, Result};

/// API keys of the providers that take one (`[online]` in the
/// configuration). Its `Debug` output only says whether each key is set.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ApiKeys {
    /// Google Books key: optional, but the keyless quota is shared by every
    /// user and often used up.
    pub google_books: Option<String>,
    /// Comic Vine key: required, Comic Vine is left out without one.
    pub comic_vine: Option<String>,
}

impl fmt::Debug for ApiKeys {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let set = |key: &Option<String>| if key.is_some() { "set" } else { "unset" };
        formatter
            .debug_struct("ApiKeys")
            .field("google_books", &set(&self.google_books))
            .field("comic_vine", &set(&self.comic_vine))
            .finish()
    }
}

/// What to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum SearchQuery {
    /// Exact lookup by ISBN — the most reliable match when available.
    Isbn(Isbn),
    /// Fuzzy lookup by title and optional author.
    Text {
        /// Title to search for.
        title: String,
        /// Author to narrow the search.
        author: Option<String>,
    },
}

impl SearchQuery {
    /// Builds the best query for `metadata`: by ISBN when known, otherwise by
    /// title and first author. Returns `None` when there is nothing to search.
    #[must_use]
    pub fn from_metadata(metadata: &BookMetadata) -> Option<Self> {
        if let Some(isbn) = &metadata.isbn {
            return Some(Self::Isbn(isbn.clone()));
        }
        let title = metadata
            .title
            .as_ref()
            .filter(|title| !title.trim().is_empty())?;
        Some(Self::Text {
            title: title.clone(),
            author: metadata.authors.first().cloned(),
        })
    }
}

/// One search result from a provider.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Candidate {
    /// Name of the provider that produced it.
    pub provider: &'static str,
    /// Provider-specific identifier, used for follow-up requests.
    pub provider_id: String,
    /// Metadata as reported by the provider.
    pub metadata: BookMetadata,
    /// URL of the cover image, when the provider exposes one.
    pub cover_url: Option<String>,
}

impl Candidate {
    /// Whether the candidate is a whole series (a Comic Vine volume, an
    /// AniList, MangaDex or MyAnimeList entry) rather than one book: its
    /// title is the series name, its year the start of the series.
    #[must_use]
    pub fn describes_series(&self) -> bool {
        matches!(
            self.provider,
            ComicVine::NAME | AniList::NAME | MangaDex::NAME | Jikan::NAME
        )
    }
}

/// Searches an online database for books matching a query.
pub trait SearchProvider: Send + Sync {
    /// Stable identifier (e.g. `"openlibrary"`), shown to the user and stored
    /// alongside matched books.
    fn name(&self) -> &'static str;

    /// Whether the provider is worth querying for this kind of media.
    fn supports(&self, kind: MediaKind) -> bool;

    /// Returns candidates, best match first.
    ///
    /// # Errors
    ///
    /// Network, HTTP or decoding failures.
    fn search(&self, query: &SearchQuery) -> impl Future<Output = Result<Vec<Candidate>>> + Send;
}

/// Fetches the synopsis (calibre's "comments") of a candidate when the search
/// endpoint does not include it.
pub trait CommentProvider: Send + Sync {
    /// Returns the synopsis, or `None` if the provider has none.
    ///
    /// # Errors
    ///
    /// Network, HTTP or decoding failures.
    fn comment(&self, candidate: &Candidate)
    -> impl Future<Output = Result<Option<String>>> + Send;
}

/// Downloads the cover of a candidate.
pub trait CoverProvider: Send + Sync {
    /// Returns the cover, or `None` if the provider has none.
    ///
    /// # Errors
    ///
    /// Network, HTTP or decoding failures.
    fn cover(&self, candidate: &Candidate) -> impl Future<Output = Result<Option<Cover>>> + Send;
}

#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod server_tests;

#[cfg(test)]
mod tests {
    use std::{
        pin::pin,
        task::{Context, Poll, Waker},
    };

    use super::*;

    /// Polls a future that never suspends (no runtime needed in core tests).
    fn ready<F: Future>(future: F) -> F::Output {
        match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("future was expected to be ready"),
        }
    }

    struct Fake;

    impl SearchProvider for Fake {
        fn name(&self) -> &'static str {
            "fake"
        }

        fn supports(&self, kind: MediaKind) -> bool {
            kind == MediaKind::Manga
        }

        async fn search(&self, query: &SearchQuery) -> Result<Vec<Candidate>> {
            let title = match query {
                SearchQuery::Isbn(isbn) => isbn.to_string(),
                SearchQuery::Text { title, .. } => title.clone(),
            };
            Ok(vec![Candidate {
                provider: self.name(),
                provider_id: "1".into(),
                metadata: BookMetadata {
                    title: Some(title),
                    ..Default::default()
                },
                cover_url: None,
            }])
        }
    }

    impl CommentProvider for Fake {
        async fn comment(&self, candidate: &Candidate) -> Result<Option<String>> {
            Ok(candidate.metadata.title.clone())
        }
    }

    impl CoverProvider for Fake {
        async fn cover(&self, _candidate: &Candidate) -> Result<Option<Cover>> {
            Ok(Some(Cover {
                media_type: "image/png".into(),
                data: vec![0x89],
            }))
        }
    }

    #[test]
    fn test_from_metadata_prefers_isbn() {
        let isbn = Isbn::parse("9780306406157").unwrap();
        let metadata = BookMetadata {
            title: Some("Title".into()),
            isbn: Some(isbn.clone()),
            ..Default::default()
        };
        assert_eq!(
            SearchQuery::from_metadata(&metadata),
            Some(SearchQuery::Isbn(isbn))
        );
    }

    #[test]
    fn test_from_metadata_falls_back_to_title_and_first_author() {
        let metadata = BookMetadata {
            title: Some("Berserk".into()),
            authors: vec!["Kentaro Miura".into(), "Studio Gaga".into()],
            ..Default::default()
        };
        assert_eq!(
            SearchQuery::from_metadata(&metadata),
            Some(SearchQuery::Text {
                title: "Berserk".into(),
                author: Some("Kentaro Miura".into())
            })
        );
    }

    #[test]
    fn test_from_metadata_without_title_or_isbn_returns_none() {
        let blank = BookMetadata {
            title: Some("  ".into()),
            ..Default::default()
        };
        assert_eq!(SearchQuery::from_metadata(&blank), None);
        assert_eq!(SearchQuery::from_metadata(&BookMetadata::default()), None);
    }

    #[test]
    fn test_describes_series_names_the_series_providers() {
        let candidate = |provider| Candidate {
            provider,
            provider_id: "1".into(),
            metadata: BookMetadata::default(),
            cover_url: None,
        };
        for provider in ["comicvine", "anilist", "mangadex", "jikan"] {
            assert!(candidate(provider).describes_series(), "{provider}");
        }
        for provider in ["openlibrary", "googlebooks", "fake"] {
            assert!(!candidate(provider).describes_series(), "{provider}");
        }
    }

    #[test]
    fn test_api_keys_debug_hides_the_keys() {
        let keys = ApiKeys {
            google_books: Some("secret-google".into()),
            comic_vine: None,
        };
        let debug = format!("{keys:?}");
        assert!(!debug.contains("secret"), "{debug}");
        assert_eq!(
            debug,
            "ApiKeys { google_books: \"set\", comic_vine: \"unset\" }"
        );
    }

    #[test]
    fn test_traits_are_implementable_with_async_fn() {
        let provider = Fake;
        assert!(provider.supports(MediaKind::Manga));
        assert!(!provider.supports(MediaKind::Book));

        let query = SearchQuery::Text {
            title: "Monster".into(),
            author: None,
        };
        let candidates = ready(provider.search(&query)).unwrap();
        assert_eq!(candidates[0].provider, "fake");
        assert_eq!(
            ready(provider.comment(&candidates[0])).unwrap().as_deref(),
            Some("Monster")
        );
        assert!(ready(provider.cover(&candidates[0])).unwrap().is_some());

        let by_isbn = SearchQuery::Isbn(Isbn::parse("9780306406157").unwrap());
        let candidates = ready(provider.search(&by_isbn)).unwrap();
        assert_eq!(
            candidates[0].metadata.title.as_deref(),
            Some("9780306406157")
        );
    }
}
