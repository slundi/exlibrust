//! AniList (GraphQL): manga series by title; no key. AniList has no ISBN
//! lookup, and a candidate is a series, not a volume.

use std::time::Duration;

use serde::Deserialize;

use super::{
    Candidate, CommentProvider, CoverProvider, SearchProvider, SearchQuery,
    common::{LIMIT, MAX_TAGS, check, clean, decode, distinct, download_cover, first_clean},
};
use crate::{
    BookMetadata, Cover, Error, HttpClient, MediaKind, Result,
    http::{HttpRequest, Service},
};

/// AniList allows 90 requests a minute (30 while degraded).
const SERVICE: Service = Service {
    name: AniList::NAME,
    interval: Duration::from_secs(2),
};
const BASE: &str = "https://graphql.anilist.co";
const QUERY: &str = "query ($search: String, $perPage: Int) { \
    Page(perPage: $perPage) { \
    media(search: $search, type: MANGA, sort: SEARCH_MATCH) { \
    id title { romaji english native } description(asHtml: false) \
    startDate { year } genres coverImage { extraLarge large } \
    staff(perPage: 10, sort: [RELEVANCE, ID]) { edges { role node { name { full } } } } \
    } } }";
/// Staff roles counted as authors, before any `(…)` detail: translators,
/// letterers and editors are left out.
const AUTHOR_ROLES: [&str; 5] = [
    "Story & Art",
    "Story",
    "Art",
    "Original Story",
    "Original Creator",
];

/// The AniList provider.
#[derive(Debug, Clone)]
pub struct AniList {
    client: HttpClient,
    base: String,
}

impl AniList {
    /// Name of the provider in candidates and errors.
    pub const NAME: &'static str = "anilist";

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

impl SearchProvider for AniList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn supports(&self, kind: MediaKind) -> bool {
        kind == MediaKind::Manga
    }

    /// Series matching the title (the author is not searchable); nothing for
    /// an ISBN.
    async fn search(&self, query: &SearchQuery) -> Result<Vec<Candidate>> {
        let SearchQuery::Text { title, .. } = query else {
            return Ok(Vec::new());
        };
        let body = serde_json::json!({
            "query": QUERY,
            "variables": { "search": title, "perPage": LIMIT },
        });
        let request = HttpRequest::post(SERVICE, &self.base, "application/json", body.to_string())?
            .header("accept", "application/json");
        let response = check(Self::NAME, self.client.send(&request).await?, |body| {
            serde_json::from_slice::<Answer>(body)
                .ok()
                .and_then(Answer::first_error)
        })?;
        let candidates = parse_search(&response.body)?;
        log::debug!("{}: {} candidates", Self::NAME, candidates.len());
        Ok(candidates)
    }
}

impl CommentProvider for AniList {
    /// The description comes with the search.
    async fn comment(&self, candidate: &Candidate) -> Result<Option<String>> {
        Ok(candidate.metadata.synopsis.clone())
    }
}

impl CoverProvider for AniList {
    async fn cover(&self, candidate: &Candidate) -> Result<Option<Cover>> {
        match &candidate.cover_url {
            Some(url) => download_cover(&self.client, SERVICE, url).await,
            None => Ok(None),
        }
    }
}

/// Answer of the search query.
fn parse_search(body: &[u8]) -> Result<Vec<Candidate>> {
    let answer: Answer = decode(AniList::NAME, body)?;
    let Some(data) = answer.data else {
        return Err(Error::Provider {
            provider: AniList::NAME,
            message: answer
                .first_error()
                .unwrap_or_else(|| "answer without data".to_owned()),
        });
    };
    Ok(data
        .page
        .media
        .into_iter()
        .map(|media| {
            let title = first_clean(
                [media.title.english, media.title.romaji, media.title.native]
                    .into_iter()
                    .flatten(),
            );
            let authors = media
                .staff
                .edges
                .into_iter()
                .filter(|edge| is_author(&edge.role))
                .map(|edge| edge.node.name.full);
            Candidate {
                provider: AniList::NAME,
                provider_id: media.id.to_string(),
                cover_url: media
                    .cover_image
                    .and_then(|cover| cover.extra_large.or(cover.large)),
                metadata: BookMetadata {
                    series: title.clone(),
                    title,
                    authors: distinct(authors, usize::MAX),
                    synopsis: media.description.and_then(clean),
                    tags: distinct(media.genres, MAX_TAGS),
                    year: media.start_date.and_then(|date| date.year),
                    ..BookMetadata::default()
                },
            }
        })
        .collect())
}

/// Whether a staff role (`Story & Art (vols 1-41)`) is an author's.
fn is_author(role: &str) -> bool {
    let base = role.split(" (").next().unwrap_or(role).trim();
    AUTHOR_ROLES.contains(&base)
}

#[derive(Deserialize)]
struct Answer {
    data: Option<Data>,
    #[serde(default)]
    errors: Vec<GraphQlError>,
}

impl Answer {
    fn first_error(self) -> Option<String> {
        self.errors.into_iter().next().map(|error| error.message)
    }
}

#[derive(Deserialize)]
struct GraphQlError {
    message: String,
}

#[derive(Deserialize)]
struct Data {
    #[serde(rename = "Page")]
    page: Page,
}

#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    media: Vec<Media>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Media {
    id: u64,
    title: Titles,
    description: Option<String>,
    start_date: Option<FuzzyDate>,
    #[serde(default)]
    genres: Vec<String>,
    cover_image: Option<CoverImage>,
    #[serde(default)]
    staff: Staff,
}

#[derive(Deserialize)]
struct Titles {
    romaji: Option<String>,
    english: Option<String>,
    native: Option<String>,
}

#[derive(Deserialize)]
struct FuzzyDate {
    year: Option<i32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CoverImage {
    extra_large: Option<String>,
    large: Option<String>,
}

#[derive(Deserialize, Default)]
struct Staff {
    #[serde(default)]
    edges: Vec<StaffEdge>,
}

#[derive(Deserialize)]
struct StaffEdge {
    #[serde(default)]
    role: String,
    node: StaffNode,
}

#[derive(Deserialize)]
struct StaffNode {
    name: StaffName,
}

#[derive(Deserialize)]
struct StaffName {
    full: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = include_str!("fixtures/anilist.json");

    #[test]
    fn test_parse_search_reads_series() {
        let candidates = parse_search(ANSWER.as_bytes()).unwrap();
        assert_eq!(candidates.len(), 2);
        let berserk = &candidates[0];
        assert_eq!(berserk.provider, "anilist");
        assert_eq!(berserk.provider_id, "30002");
        assert_eq!(
            berserk.cover_url.as_deref(),
            Some(
                "https://s4.anilist.co/file/anilistcdn/media/manga/cover/large/\
                 bx30002-Cul4OeN7bYtn.jpg"
            )
        );
        let metadata = &berserk.metadata;
        assert_eq!(metadata.title.as_deref(), Some("Berserk"));
        assert_eq!(metadata.series.as_deref(), Some("Berserk"));
        assert_eq!(metadata.authors, ["Kentarou Miura", "Studio Gaga"]);
        assert_eq!(metadata.year, Some(1989));
        assert_eq!(metadata.tags, ["Action", "Adventure", "Drama", "Fantasy"]);
        assert!(
            metadata
                .synopsis
                .as_deref()
                .unwrap()
                .starts_with("His name is Guts")
        );

        let gluttony = &candidates[1].metadata;
        assert_eq!(gluttony.title.as_deref(), Some("Berserk of Gluttony"));
        assert_eq!(gluttony.authors, ["Daisuke Takino", "Ichika Isshiki"]);
    }

    #[test]
    fn test_parse_search_reports_graphql_errors() {
        let body =
            br#"{"data": null, "errors": [{"message": "Too Many Requests.", "status": 429}]}"#;
        match parse_search(body) {
            Err(Error::Provider { provider, message }) => {
                assert_eq!(provider, "anilist");
                assert_eq!(message, "Too Many Requests.");
            }
            other => panic!("{other:?}"),
        }
        assert!(parse_search(b"{}").is_err());
    }

    #[test]
    fn test_parse_search_prefers_the_english_title() {
        let body = r#"{"data": {"Page": {"media": [{"id": 1,
            "title": {"romaji": "Shingeki no Kyojin", "english": "Attack on Titan", "native": null}},
            {"id": 2, "title": {"romaji": " ", "english": null, "native": "進撃"}}]}}}"#;
        let candidates = parse_search(body.as_bytes()).unwrap();
        assert_eq!(
            candidates[0].metadata.title.as_deref(),
            Some("Attack on Titan")
        );
        assert_eq!(candidates[1].metadata.title.as_deref(), Some("進撃"));
        assert!(candidates[1].metadata.authors.is_empty());
    }

    #[test]
    fn test_is_author_keeps_creators_only() {
        for role in [
            "Story & Art",
            "Story & Art (vols 1-41)",
            "Story",
            "Art",
            "Original Story",
        ] {
            assert!(is_author(role), "{role}");
        }
        for role in [
            "Translator (French)",
            "Touch-up Art & Lettering (English)",
            "Supervisor (vols 41- )",
            "",
        ] {
            assert!(!is_author(role), "{role}");
        }
    }
}
