//! Matching a book against the candidates of the online providers:
//! normalised titles and authors, volume numbers from file names, scores,
//! automatic choice above a threshold, and the merge of the chosen
//! candidate with the others that describe the same book.
//!
//! The flow, for one book:
//!
//! 1. [`MatchTarget::from_book`] (or [`MatchTarget::new`]) gathers what is
//!    known locally, the volume number included;
//! 2. [`lookup`] sends [`MatchTarget::search_query`] to each provider of
//!    [`Provider::for_kind`](crate::Provider::for_kind) and [`rank`]s
//!    every candidate, best first;
//! 3. a failing provider is reported, the others' candidates kept;
//! 4. [`auto_pick`] chooses one when the match is certain, otherwise the
//!    user does;
//! 5. [`combine`] fills the gaps of the chosen candidate from the agreeing
//!    ones, in provider priority order, and
//!    [`Library::merge_metadata`](crate::Library::merge_metadata) applies
//!    the result, leaving the locked fields alone.
//!
//! [`BookFetch`] runs this flow for certain matches only (fetch on many
//! books, the `fetch-metadata` command): [`BookFetch::decide`] tells what to
//! do with the answers, [`Library::apply_match`](crate::Library::apply_match)
//! applies a match and its cover.

mod fetch;
mod lookup;
mod merge;
mod normalise;
mod score;
mod synopsis;
mod volume;

use std::path::Path;

pub use fetch::{BookFetch, FetchDecision};
pub use lookup::{CertainMatch, Lookup, lookup};
pub use merge::{combine, cover_source};
pub use normalise::{normalise_author, normalise_title};
pub use score::{AUTO_APPLY, Score, Scored, auto_pick, rank, score};
pub use synopsis::plain_synopsis;
pub use volume::volume_number;

use crate::{Book, BookMetadata, MediaKind, SearchQuery};

/// A book to match: its metadata, its kind, and its volume number.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchTarget {
    /// Metadata known locally.
    pub metadata: BookMetadata,
    /// Book, comic or manga.
    pub kind: MediaKind,
    /// Volume number: the position in the series when known, otherwise read
    /// from the file name, then from the title.
    pub volume: Option<f32>,
}

impl MatchTarget {
    /// A target for `metadata`; `file_name` (with or without its folder and
    /// extension) gives the volume number when the metadata has none.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::{BookMetadata, MediaKind, matching::MatchTarget};
    ///
    /// let metadata = BookMetadata { title: Some("Berserk".into()), ..Default::default() };
    /// let target = MatchTarget::new(metadata, MediaKind::Manga, Some("Berserk T03.cbz"));
    /// assert_eq!(target.volume, Some(3.0));
    /// ```
    #[must_use]
    pub fn new(metadata: BookMetadata, kind: MediaKind, file_name: Option<&str>) -> Self {
        let from_file = file_name
            .map(|name| {
                let path = Path::new(name);
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or(name)
                    .to_owned()
            })
            .and_then(|stem| volume_number(&stem));
        let volume = metadata
            .series_index
            .or(from_file)
            .or_else(|| metadata.title.as_deref().and_then(volume_number));
        Self {
            metadata,
            kind,
            volume,
        }
    }

    /// The target of a library book, its volume number read from the name of
    /// its first file.
    #[must_use]
    pub fn from_book(book: &Book) -> Self {
        let file_name = book
            .files
            .first()
            .and_then(|file| file.path.file_name())
            .and_then(|name| name.to_str());
        Self::new(book.metadata.clone(), book.media_kind, file_name)
    }

    /// What to ask the providers: the ISBN when known; otherwise the title
    /// without its volume number (the series first for comics and manga,
    /// whose providers know series), with the first author. `None` when
    /// there is nothing to search.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::{BookMetadata, MediaKind, SearchQuery, matching::MatchTarget};
    ///
    /// let metadata = BookMetadata { title: Some("Berserk T03".into()), ..Default::default() };
    /// let target = MatchTarget::new(metadata, MediaKind::Manga, None);
    /// assert_eq!(
    ///     target.search_query(),
    ///     Some(SearchQuery::Text { title: "Berserk".into(), author: None })
    /// );
    /// ```
    #[must_use]
    pub fn search_query(&self) -> Option<SearchQuery> {
        let metadata = &self.metadata;
        if let Some(isbn) = &metadata.isbn {
            return Some(SearchQuery::Isbn(isbn.clone()));
        }
        let non_blank = |text: &String| (!text.trim().is_empty()).then(|| text.trim().to_owned());
        let title = metadata
            .title
            .as_ref()
            .and_then(non_blank)
            .map(|title| volume::strip_volume(&title).unwrap_or(title));
        let series = metadata.series.as_ref().and_then(non_blank);
        let title = match self.kind {
            MediaKind::Book => title.or(series),
            MediaKind::Comic | MediaKind::Manga => series.or(title),
        }?;
        Some(SearchQuery::Text {
            title,
            author: metadata.authors.first().cloned(),
        })
    }
}

#[cfg(test)]
mod score_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Isbn;

    fn metadata(title: Option<&str>, series: Option<&str>) -> BookMetadata {
        BookMetadata {
            title: title.map(str::to_owned),
            series: series.map(str::to_owned),
            ..BookMetadata::default()
        }
    }

    #[test]
    fn test_volume_comes_from_index_then_file_then_title() {
        let mut indexed = metadata(Some("Berserk v2"), None);
        indexed.series_index = Some(7.0);
        assert_eq!(
            MatchTarget::new(indexed, MediaKind::Manga, Some("v3.cbz")).volume,
            Some(7.0)
        );
        let untitled = metadata(Some("Berserk v2"), None);
        assert_eq!(
            MatchTarget::new(
                untitled.clone(),
                MediaKind::Manga,
                Some("/books/v1/Berserk v03.cbz")
            )
            .volume,
            Some(3.0)
        );
        assert_eq!(
            MatchTarget::new(untitled, MediaKind::Manga, Some("Berserk.cbz")).volume,
            Some(2.0)
        );
        assert_eq!(
            MatchTarget::new(metadata(None, None), MediaKind::Book, None).volume,
            None
        );
    }

    #[test]
    fn test_search_query_prefers_isbn() {
        let mut known = metadata(Some("Dune"), None);
        let isbn = Isbn::parse("9780441172719").unwrap();
        known.isbn = Some(isbn.clone());
        assert_eq!(
            MatchTarget::new(known, MediaKind::Book, None).search_query(),
            Some(SearchQuery::Isbn(isbn))
        );
    }

    #[test]
    fn test_search_query_picks_title_or_series_by_kind() {
        let mut both = metadata(Some("The Black Swordsman"), Some("Berserk"));
        both.authors = vec!["Kentaro Miura".into()];
        let query = |kind| MatchTarget::new(both.clone(), kind, None).search_query();
        assert_eq!(
            query(MediaKind::Manga),
            Some(SearchQuery::Text {
                title: "Berserk".into(),
                author: Some("Kentaro Miura".into())
            })
        );
        assert_eq!(
            query(MediaKind::Book),
            Some(SearchQuery::Text {
                title: "The Black Swordsman".into(),
                author: Some("Kentaro Miura".into())
            })
        );
        let series_only = metadata(Some("  "), Some("Dune"));
        assert_eq!(
            MatchTarget::new(series_only, MediaKind::Book, None).search_query(),
            Some(SearchQuery::Text {
                title: "Dune".into(),
                author: None
            })
        );
        assert_eq!(
            MatchTarget::new(metadata(None, None), MediaKind::Comic, None).search_query(),
            None
        );
    }
}
