//! Providers against the real services, ignored by default (network, quotas,
//! data that changes). Run them with
//! `cargo test -p exlibrust-core provider::live_tests -- --ignored`.
//! Comic Vine runs when `COMIC_VINE_KEY` is set, Google Books uses
//! `GOOGLE_BOOKS_KEY` when it is.

use super::*;
use crate::{HttpClient, HttpOptions};

fn client() -> HttpClient {
    HttpClient::new(HttpOptions::default(), None).unwrap()
}

fn text(title: &str) -> SearchQuery {
    SearchQuery::Text {
        title: title.into(),
        author: None,
    }
}

fn dune() -> SearchQuery {
    SearchQuery::Isbn(Isbn::parse("9780441172719").unwrap())
}

/// The first candidate, checked to have a title, and its cover.
async fn first_with_cover(provider: &Provider, query: &SearchQuery) -> Candidate {
    let candidates = provider.search(query).await.unwrap();
    let first = candidates.into_iter().next().expect("a candidate");
    assert!(first.metadata.title.is_some(), "{first:?}");
    let cover = provider.cover(&first).await.unwrap().expect("a cover");
    assert!(cover.media_type.starts_with("image/"));
    first
}

#[tokio::test]
#[ignore = "network"]
async fn test_live_openlibrary() {
    let provider = Provider::OpenLibrary(OpenLibrary::new(client()));
    let edition = first_with_cover(&provider, &dune()).await;
    assert_eq!(edition.metadata.authors, ["Frank Herbert"]);
    assert!(provider.comment(&edition).await.unwrap().is_some());
    let work = first_with_cover(&provider, &text("Dune")).await;
    assert!(provider.comment(&work).await.unwrap().is_some());
}

#[tokio::test]
#[ignore = "network"]
async fn test_live_google_books() {
    let key = std::env::var("GOOGLE_BOOKS_KEY").ok();
    let provider = Provider::GoogleBooks(GoogleBooks::new(client(), key));
    let candidate = first_with_cover(&provider, &dune()).await;
    assert!(candidate.metadata.isbn.is_some());
}

#[tokio::test]
#[ignore = "network"]
async fn test_live_comic_vine() {
    let Ok(key) = std::env::var("COMIC_VINE_KEY") else {
        return;
    };
    let provider = Provider::ComicVine(ComicVine::new(client(), key));
    first_with_cover(&provider, &text("Watchmen")).await;
}

#[tokio::test]
#[ignore = "network"]
async fn test_live_manga_providers() {
    let client = client();
    for provider in [
        Provider::AniList(AniList::new(client.clone())),
        Provider::MangaDex(MangaDex::new(client.clone())),
        Provider::Jikan(Jikan::new(client.clone())),
    ] {
        let candidate = first_with_cover(&provider, &text("Berserk")).await;
        assert!(
            !candidate.metadata.authors.is_empty(),
            "{}: {candidate:?}",
            provider.name()
        );
    }
}
