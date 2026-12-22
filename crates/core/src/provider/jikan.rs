//! Jikan: MyAnimeList data without the official API's client ID; manga
//! series by title, no key. No ISBN lookup, and a candidate is a series.

use std::time::Duration;

use serde::Deserialize;

use super::{
    Candidate, CommentProvider, CoverProvider, SearchProvider, SearchQuery,
    common::{LIMIT, MAX_TAGS, check, clean, decode, distinct, download_cover},
};
use crate::{
    BookMetadata, Cover, HttpClient, MediaKind, Result,
    http::{HttpRequest, Service},
};

/// Jikan allows 3 requests a second and 60 a minute.
const SERVICE: Service = Service {
    name: Jikan::NAME,
    interval: Duration::from_secs(1),
};
const BASE: &str = "https://api.jikan.moe/v4";
/// Credit line MyAnimeList appends to its own synopses.
const MAL_CREDIT: &str = "[Written by MAL Rewrite]";

/// The Jikan provider.
#[derive(Debug, Clone)]
pub struct Jikan {
    client: HttpClient,
    base: String,
}

impl Jikan {
    /// Name of the provider in candidates and errors.
    pub const NAME: &'static str = "jikan";

    /// The provider, sending its requests through `client`.
    #[must_use]
    pub fn new(client: HttpClient) -> Self {
        Self {
            client,
            base: BASE.to_owned(),
        }
    }

    /// The provider asking `base` (tests).
    #[cfg(test)]
    pub(super) fn with_base(client: HttpClient, base: &str) -> Self {
        Self {
            client,
            base: base.to_owned(),
        }
    }
}

impl SearchProvider for Jikan {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn supports(&self, kind: MediaKind) -> bool {
        kind == MediaKind::Manga
    }

    /// Series matching the title; nothing for an ISBN.
    async fn search(&self, query: &SearchQuery) -> Result<Vec<Candidate>> {
        let SearchQuery::Text { title, .. } = query else {
            return Ok(Vec::new());
        };
        let request = HttpRequest::get(SERVICE, &format!("{}/manga", self.base))?
            .query("q", title)
            .query("limit", &LIMIT.to_string());
        let response = check(Self::NAME, self.client.send(&request).await?, |body| {
            #[derive(Deserialize)]
            struct Failure {
                message: String,
            }
            serde_json::from_slice::<Failure>(body)
                .ok()
                .map(|failure| failure.message)
        })?;
        let candidates = parse_search(&response.body)?;
        log::debug!("{}: {} candidates", Self::NAME, candidates.len());
        Ok(candidates)
    }
}

impl CommentProvider for Jikan {
    /// The synopsis comes with the search.
    async fn comment(&self, candidate: &Candidate) -> Result<Option<String>> {
        Ok(candidate.metadata.synopsis.clone())
    }
}

impl CoverProvider for Jikan {
    async fn cover(&self, candidate: &Candidate) -> Result<Option<Cover>> {
        match &candidate.cover_url {
            Some(url) => download_cover(&self.client, SERVICE, url).await,
            None => Ok(None),
        }
    }
}

/// Answer of `/manga`.
fn parse_search(body: &[u8]) -> Result<Vec<Candidate>> {
    let answer: Answer = decode(Jikan::NAME, body)?;
    Ok(answer
        .data
        .into_iter()
        .map(|manga| {
            let title = manga
                .title_english
                .and_then(clean)
                .or_else(|| manga.title.and_then(clean));
            let tags = manga
                .genres
                .into_iter()
                .chain(manga.demographics)
                .map(|genre| genre.name);
            Candidate {
                provider: Jikan::NAME,
                provider_id: manga.mal_id.to_string(),
                cover_url: manga.images.and_then(|images| {
                    images
                        .jpg
                        .and_then(|jpg| jpg.large_image_url.or(jpg.image_url))
                }),
                metadata: BookMetadata {
                    series: title.clone(),
                    title,
                    authors: distinct(
                        manga.authors.iter().map(|author| first_last(&author.name)),
                        usize::MAX,
                    ),
                    synopsis: manga.synopsis.as_deref().and_then(synopsis),
                    tags: distinct(tags, MAX_TAGS),
                    year: manga
                        .published
                        .and_then(|published| published.prop)
                        .and_then(|prop| prop.from)
                        .and_then(|from| from.year),
                    ..BookMetadata::default()
                },
            }
        })
        .collect())
}

/// MyAnimeList's `Miura, Kentarou` as `Kentarou Miura`.
fn first_last(name: &str) -> String {
    match name.split_once(", ") {
        Some((last, first)) if !first.contains(',') => format!("{} {}", first.trim(), last.trim()),
        _ => name.trim().to_owned(),
    }
}

/// The synopsis without MyAnimeList's credit line.
fn synopsis(text: &str) -> Option<String> {
    clean(text.trim_end().strip_suffix(MAL_CREDIT).unwrap_or(text))
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    data: Vec<Manga>,
}

#[derive(Deserialize)]
struct Manga {
    mal_id: u64,
    title: Option<String>,
    title_english: Option<String>,
    images: Option<Images>,
    published: Option<Published>,
    synopsis: Option<String>,
    #[serde(default)]
    authors: Vec<Named>,
    #[serde(default)]
    genres: Vec<Named>,
    #[serde(default)]
    demographics: Vec<Named>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct Images {
    jpg: Option<ImageUrls>,
}

#[derive(Deserialize)]
struct ImageUrls {
    image_url: Option<String>,
    large_image_url: Option<String>,
}

#[derive(Deserialize)]
struct Published {
    prop: Option<PublishedProp>,
}

#[derive(Deserialize)]
struct PublishedProp {
    from: Option<DateParts>,
}

#[derive(Deserialize)]
struct DateParts {
    year: Option<i32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = include_str!("fixtures/jikan.json");

    #[test]
    fn test_parse_search_reads_series() {
        let candidates = parse_search(ANSWER.as_bytes()).unwrap();
        assert_eq!(candidates.len(), 2);
        let berserk = &candidates[0];
        assert_eq!(berserk.provider, "jikan");
        assert_eq!(berserk.provider_id, "2");
        assert_eq!(
            berserk.cover_url.as_deref(),
            Some("https://cdn.myanimelist.net/images/manga/1/157897l.jpg")
        );
        let metadata = &berserk.metadata;
        assert_eq!(metadata.title.as_deref(), Some("Berserk"));
        assert_eq!(metadata.series.as_deref(), Some("Berserk"));
        assert_eq!(metadata.authors, ["Kentarou Miura", "Studio Gaga"]);
        assert_eq!(metadata.tags, ["Action", "Horror", "Seinen"]);
        assert_eq!(metadata.year, Some(1989));
        assert_eq!(
            metadata.synopsis.as_deref(),
            Some(
                "Guts, a former mercenary now known as the \"Black Swordsman,\" is out for revenge."
            )
        );

        let prototype = &candidates[1];
        assert_eq!(
            prototype.metadata.title.as_deref(),
            Some("Berserk Prototype")
        );
        assert!(prototype.cover_url.is_none());
        assert!(prototype.metadata.year.is_none());
        assert!(prototype.metadata.synopsis.is_none());
    }

    #[test]
    fn test_parse_search_rejects_other_answers() {
        assert!(parse_search(br#"{"data": []}"#).unwrap().is_empty());
        assert!(parse_search(b"<html>").is_err());
    }

    #[test]
    fn test_first_last_reorders_mal_names() {
        assert_eq!(first_last("Miura, Kentarou"), "Kentarou Miura");
        assert_eq!(first_last("Studio Gaga"), "Studio Gaga");
        assert_eq!(first_last("CLAMP"), "CLAMP");
        assert_eq!(first_last("A, B, C"), "A, B, C");
    }

    #[test]
    fn test_synopsis_drops_the_credit_line() {
        assert_eq!(
            synopsis("Story.\n\n[Written by MAL Rewrite]\n").as_deref(),
            Some("Story.")
        );
        assert_eq!(synopsis("Story."), Some("Story.".into()));
        assert_eq!(synopsis("[Written by MAL Rewrite]"), None);
    }
}
