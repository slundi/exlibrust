//! Comic Vine: western comics by title, as volumes (a series and its
//! issues); an API key is required. Comic Vine has no ISBN lookup.

use std::time::Duration;

use serde::Deserialize;

use super::{
    Candidate, CommentProvider, CoverProvider, SearchProvider, SearchQuery,
    common::{LIMIT, check, clean, decode, download_cover},
};
use crate::{
    BookMetadata, Cover, Error, HttpClient, MediaKind, Result,
    http::{HttpRequest, Service},
    metadata::parse_year,
};

const SERVICE: Service = Service {
    name: ComicVine::NAME,
    interval: Duration::from_secs(1),
};
const BASE: &str = "https://comicvine.gamespot.com/api";
/// Fields asked from the search (the default set is much larger).
const FIELDS: &str = "id,name,publisher,start_year,image,description,deck";
/// `status_code` of a successful answer.
const OK: i64 = 1;

/// The Comic Vine provider.
#[derive(Clone)]
pub struct ComicVine {
    client: HttpClient,
    key: String,
    base: String,
}

impl std::fmt::Debug for ComicVine {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ComicVine")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

impl ComicVine {
    /// Name of the provider in candidates and errors.
    pub const NAME: &'static str = "comicvine";

    /// The provider, sending its requests through `client` with the API
    /// `key`.
    #[must_use]
    pub fn new(client: HttpClient, key: String) -> Self {
        Self {
            client,
            key,
            base: BASE.to_owned(),
        }
    }

    /// The provider asking `base` (tests).
    #[cfg(test)]
    pub(super) fn with_base(client: HttpClient, key: &str, base: &str) -> Self {
        Self {
            client,
            key: key.to_owned(),
            base: base.to_owned(),
        }
    }
}

impl SearchProvider for ComicVine {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn supports(&self, kind: MediaKind) -> bool {
        kind == MediaKind::Comic
    }

    /// Volumes named like the title; nothing for an ISBN.
    async fn search(&self, query: &SearchQuery) -> Result<Vec<Candidate>> {
        let SearchQuery::Text { title, .. } = query else {
            return Ok(Vec::new());
        };
        let request = HttpRequest::get(SERVICE, &format!("{}/search/", self.base))?
            .query("api_key", &self.key)
            .query("format", "json")
            .query("resources", "volume")
            .query("query", title)
            .query("limit", &LIMIT.to_string())
            .query("field_list", FIELDS);
        let response = check(Self::NAME, self.client.send(&request).await?, |body| {
            serde_json::from_slice::<Status>(body)
                .ok()
                .map(|status| status.error)
        })?;
        let candidates = parse_search(&response.body)?;
        log::debug!("{}: {} candidates", Self::NAME, candidates.len());
        Ok(candidates)
    }
}

impl CommentProvider for ComicVine {
    /// The description comes with the search.
    async fn comment(&self, candidate: &Candidate) -> Result<Option<String>> {
        Ok(candidate.metadata.synopsis.clone())
    }
}

impl CoverProvider for ComicVine {
    async fn cover(&self, candidate: &Candidate) -> Result<Option<Cover>> {
        match &candidate.cover_url {
            Some(url) => download_cover(&self.client, SERVICE, url).await,
            None => Ok(None),
        }
    }
}

/// Answer of `/search/?resources=volume`. Comic Vine reports failures in
/// `status_code` and `error`, sometimes with a 200.
fn parse_search(body: &[u8]) -> Result<Vec<Candidate>> {
    let status: Status = decode(ComicVine::NAME, body)?;
    if status.status_code != OK {
        return Err(Error::Provider {
            provider: ComicVine::NAME,
            message: status.error,
        });
    }
    let answer: SearchAnswer = decode(ComicVine::NAME, body)?;
    Ok(answer
        .results
        .into_iter()
        .map(|volume| {
            let name = volume.name.and_then(clean);
            Candidate {
                provider: ComicVine::NAME,
                provider_id: format!("4050-{}", volume.id),
                cover_url: volume
                    .image
                    .and_then(|image| image.super_url.or(image.original_url)),
                metadata: BookMetadata {
                    title: name.clone(),
                    series: name,
                    synopsis: volume
                        .description
                        .and_then(clean)
                        .or_else(|| volume.deck.and_then(clean)),
                    publisher: volume.publisher.and_then(|publisher| clean(publisher.name)),
                    year: volume.start_year.as_deref().and_then(parse_year),
                    ..BookMetadata::default()
                },
            }
        })
        .collect())
}

#[derive(Deserialize)]
struct Status {
    #[serde(default)]
    error: String,
    status_code: i64,
}

#[derive(Deserialize)]
struct SearchAnswer {
    #[serde(default)]
    results: Vec<Volume>,
}

#[derive(Deserialize)]
struct Volume {
    id: u64,
    name: Option<String>,
    publisher: Option<Publisher>,
    start_year: Option<String>,
    image: Option<Image>,
    description: Option<String>,
    deck: Option<String>,
}

#[derive(Deserialize)]
struct Publisher {
    name: String,
}

#[derive(Deserialize)]
struct Image {
    super_url: Option<String>,
    original_url: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = include_str!("fixtures/comic_vine.json");

    #[test]
    fn test_parse_search_reads_volumes() {
        let candidates = parse_search(ANSWER.as_bytes()).unwrap();
        assert_eq!(candidates.len(), 2);
        let watchmen = &candidates[0];
        assert_eq!(watchmen.provider, "comicvine");
        assert_eq!(watchmen.provider_id, "4050-3437");
        assert_eq!(
            watchmen.cover_url.as_deref(),
            Some("https://comicvine.gamespot.com/a/uploads/scale_large/6/67663/3196287-01.jpg")
        );
        let metadata = &watchmen.metadata;
        assert_eq!(metadata.title.as_deref(), Some("Watchmen"));
        assert_eq!(metadata.series.as_deref(), Some("Watchmen"));
        assert_eq!(metadata.publisher.as_deref(), Some("DC Comics"));
        assert_eq!(metadata.year, Some(1986));
        assert!(
            metadata
                .synopsis
                .as_deref()
                .unwrap()
                .starts_with("<p>Set in")
        );

        let bare = &candidates[1];
        assert_eq!(
            bare.metadata.synopsis.as_deref(),
            Some("A short description only.")
        );
        assert!(bare.cover_url.is_none());
        assert!(bare.metadata.publisher.is_none());
        assert!(bare.metadata.year.is_none());
    }

    #[test]
    fn test_parse_search_reports_comic_vine_errors() {
        let body = br#"{"error": "Invalid API Key", "status_code": 100, "results": []}"#;
        match parse_search(body) {
            Err(Error::Provider { provider, message }) => {
                assert_eq!(provider, "comicvine");
                assert_eq!(message, "Invalid API Key");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn test_debug_hides_the_key() {
        let client = HttpClient::new(crate::HttpOptions::default(), None).unwrap();
        let debug = format!("{:?}", ComicVine::new(client, "secret".into()));
        assert!(!debug.contains("secret"), "{debug}");
    }
}
