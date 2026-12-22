//! MangaDex (REST): manga series by title; no key. MangaDex has no ISBN
//! lookup, and a candidate is a series, not a volume.

use std::{collections::BTreeMap, time::Duration};

use serde::Deserialize;

use super::{
    Candidate, CommentProvider, CoverProvider, SearchProvider, SearchQuery,
    common::{LIMIT, MAX_TAGS, check, clean, decode, distinct, download_cover},
};
use crate::{
    BookMetadata, Cover, Error, HttpClient, MediaKind, Result,
    http::{HttpRequest, Service},
};

/// MangaDex allows 5 requests a second.
const SERVICE: Service = Service {
    name: MangaDex::NAME,
    interval: Duration::from_millis(250),
};
const BASE: &str = "https://api.mangadex.org";
const UPLOADS: &str = "https://uploads.mangadex.org";
/// Languages of the title, best first, before any other.
const TITLE_LANGUAGES: [&str; 2] = ["en", "ja-ro"];

/// Titles, descriptions and tag names: language code → text.
type Localized = BTreeMap<String, String>;

/// The MangaDex provider.
#[derive(Debug, Clone)]
pub struct MangaDex {
    client: HttpClient,
    base: String,
    uploads: String,
}

impl MangaDex {
    /// Name of the provider in candidates and errors.
    pub const NAME: &'static str = "mangadex";

    /// The provider, sending its requests through `client`.
    #[must_use]
    pub fn new(client: HttpClient) -> Self {
        Self {
            client,
            base: BASE.to_owned(),
            uploads: UPLOADS.to_owned(),
        }
    }

    /// The provider asking `base` for everything (tests).
    #[cfg(test)]
    pub(crate) fn with_base(client: HttpClient, base: &str) -> Self {
        Self {
            client,
            base: base.to_owned(),
            uploads: base.to_owned(),
        }
    }
}

impl SearchProvider for MangaDex {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn supports(&self, kind: MediaKind) -> bool {
        kind == MediaKind::Manga
    }

    /// Series matching the title (the author is not searchable by name);
    /// nothing for an ISBN.
    async fn search(&self, query: &SearchQuery) -> Result<Vec<Candidate>> {
        let SearchQuery::Text { title, .. } = query else {
            return Ok(Vec::new());
        };
        let request = HttpRequest::get(SERVICE, &format!("{}/manga", self.base))?
            .query("title", title)
            .query("limit", &LIMIT.to_string())
            .query("includes[]", "author")
            .query("includes[]", "artist")
            .query("includes[]", "cover_art")
            .query("order[relevance]", "desc");
        let response = check(Self::NAME, self.client.send(&request).await?, |body| {
            serde_json::from_slice::<Answer>(body)
                .ok()
                .and_then(Answer::first_error)
        })?;
        let candidates = parse_search(&response.body, &self.uploads)?;
        log::debug!("{}: {} candidates", Self::NAME, candidates.len());
        Ok(candidates)
    }
}

impl CommentProvider for MangaDex {
    /// The description comes with the search.
    async fn comment(&self, candidate: &Candidate) -> Result<Option<String>> {
        Ok(candidate.metadata.synopsis.clone())
    }
}

impl CoverProvider for MangaDex {
    async fn cover(&self, candidate: &Candidate) -> Result<Option<Cover>> {
        match &candidate.cover_url {
            Some(url) => download_cover(&self.client, SERVICE, url).await,
            None => Ok(None),
        }
    }
}

/// Answer of `/manga`.
fn parse_search(body: &[u8], uploads: &str) -> Result<Vec<Candidate>> {
    let answer: Answer = decode(MangaDex::NAME, body)?;
    if answer.result != "ok" {
        return Err(Error::Provider {
            provider: MangaDex::NAME,
            message: answer
                .first_error()
                .unwrap_or_else(|| "the search failed".to_owned()),
        });
    }
    Ok(answer
        .data
        .into_iter()
        .map(|manga| {
            let attributes = manga.attributes;
            let title = title(&attributes.title, &attributes.alt_titles);
            let mut people: Vec<(&str, &str)> = Vec::new();
            let mut cover = None;
            for relation in &manga.relationships {
                let Some(related) = &relation.attributes else {
                    continue;
                };
                match (relation.kind.as_str(), &related.name, &related.file_name) {
                    ("author" | "artist", Some(name), _) => {
                        if !people.iter().any(|(id, _)| *id == relation.id) {
                            people.push((&relation.id, name));
                        }
                    }
                    ("cover_art", _, Some(file)) if cover.is_none() => {
                        cover = cover_url(uploads, &manga.id, file);
                    }
                    _ => {}
                }
            }
            let genres = attributes
                .tags
                .iter()
                .filter(|tag| tag.attributes.group == "genre")
                .filter_map(|tag| tag.attributes.name.get("en"));
            Candidate {
                provider: MangaDex::NAME,
                cover_url: cover,
                metadata: BookMetadata {
                    series: title.clone(),
                    title,
                    authors: distinct(people.into_iter().map(|(_, name)| name), usize::MAX),
                    synopsis: localized(&attributes.description, &["en"]),
                    tags: distinct(genres, MAX_TAGS),
                    year: attributes.year,
                    ..BookMetadata::default()
                },
                provider_id: manga.id,
            }
        })
        .collect())
}

/// The English title, from the main title or the alternative ones, then the
/// romanised Japanese one, then any.
fn title(main: &Localized, alternatives: &[Localized]) -> Option<String> {
    let english = || {
        alternatives
            .iter()
            .find_map(|alternative| alternative.get("en").and_then(clean))
    };
    main.get("en")
        .and_then(clean)
        .or_else(english)
        .or_else(|| localized(main, &TITLE_LANGUAGES))
}

/// The text in the first of `languages` there is, otherwise in any language.
fn localized(texts: &Localized, languages: &[&str]) -> Option<String> {
    languages
        .iter()
        .find_map(|language| texts.get(*language).and_then(clean))
        .or_else(|| texts.values().find_map(clean))
}

/// `uploads/covers/<manga>/<file>`, when both are plain names.
fn cover_url(uploads: &str, manga: &str, file: &str) -> Option<String> {
    let plain = |name: &str| {
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_'))
            && !name.contains("..")
    };
    (plain(manga) && plain(file)).then(|| format!("{uploads}/covers/{manga}/{file}"))
}

#[derive(Deserialize)]
struct Answer {
    result: String,
    #[serde(default)]
    data: Vec<Manga>,
    #[serde(default)]
    errors: Vec<ApiError>,
}

impl Answer {
    fn first_error(self) -> Option<String> {
        self.errors
            .into_iter()
            .next()
            .map(|error| error.detail.unwrap_or(error.title))
    }
}

#[derive(Deserialize)]
struct ApiError {
    #[serde(default)]
    title: String,
    detail: Option<String>,
}

#[derive(Deserialize)]
struct Manga {
    id: String,
    attributes: Attributes,
    #[serde(default)]
    relationships: Vec<Relationship>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attributes {
    #[serde(default)]
    title: Localized,
    #[serde(default)]
    alt_titles: Vec<Localized>,
    #[serde(default, deserialize_with = "map_or_empty")]
    description: Localized,
    year: Option<i32>,
    #[serde(default)]
    tags: Vec<Tag>,
}

#[derive(Deserialize)]
struct Tag {
    attributes: TagAttributes,
}

#[derive(Deserialize)]
struct TagAttributes {
    #[serde(default)]
    name: Localized,
    #[serde(default)]
    group: String,
}

#[derive(Deserialize)]
struct Relationship {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    attributes: Option<RelatedAttributes>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RelatedAttributes {
    name: Option<String>,
    file_name: Option<String>,
}

/// MangaDex writes an empty localized text as `[]` rather than `{}`; any
/// value but an object of texts counts as empty.
fn map_or_empty<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Localized, D::Error> {
    let serde_json::Value::Object(texts) = serde_json::Value::deserialize(deserializer)? else {
        return Ok(Localized::new());
    };
    Ok(texts
        .into_iter()
        .filter_map(|(language, text)| match text {
            serde_json::Value::String(text) => Some((language, text)),
            _ => None,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = include_str!("fixtures/mangadex.json");

    #[test]
    fn test_parse_search_reads_series() {
        let candidates = parse_search(ANSWER.as_bytes(), "https://uploads.example").unwrap();
        assert_eq!(candidates.len(), 2);
        let berserk = &candidates[0];
        assert_eq!(berserk.provider, "mangadex");
        assert_eq!(berserk.provider_id, "801513ba-a712-498c-8f57-cae55b38cc92");
        assert_eq!(
            berserk.cover_url.as_deref(),
            Some(
                "https://uploads.example/covers/801513ba-a712-498c-8f57-cae55b38cc92/\
                 81e1c82d-6672-400c-8c58-4ff9bfb89031.jpg"
            )
        );
        let metadata = &berserk.metadata;
        assert_eq!(metadata.title.as_deref(), Some("Berserk"));
        assert_eq!(metadata.series.as_deref(), Some("Berserk"));
        assert_eq!(
            metadata.authors,
            ["Miura Kentarou", "Mori Kouji", "Studio Gaga"]
        );
        assert_eq!(metadata.year, Some(1989));
        assert_eq!(metadata.tags, ["Action", "Psychological"]);
        assert!(
            metadata
                .synopsis
                .as_deref()
                .unwrap()
                .starts_with("From Dark Horse:")
        );

        let solo = &candidates[1].metadata;
        assert!(
            solo.title
                .as_deref()
                .unwrap()
                .starts_with("VRMMO Chronicles")
        );
        assert_eq!(solo.authors, ["Digishoku"]);
    }

    #[test]
    fn test_parse_search_reports_mangadex_errors() {
        let body = br#"{"result": "error", "errors": [{"id": "x", "status": 400,
            "title": "Bad Request", "detail": "Error validating /limit"}]}"#;
        match parse_search(body, UPLOADS) {
            Err(Error::Provider { provider, message }) => {
                assert_eq!(provider, "mangadex");
                assert_eq!(message, "Error validating /limit");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn test_empty_descriptions_may_be_lists() {
        let body = r#"{"result": "ok", "data": [{"id": "abc", "attributes": {
            "title": {"ko": "제목"}, "altTitles": [], "description": [], "year": null, "tags": []},
            "relationships": [{"id": "c", "type": "cover_art", "attributes": {"fileName": "../x.jpg"}}]}]}"#;
        let candidates = parse_search(body.as_bytes(), UPLOADS).unwrap();
        let candidate = &candidates[0];
        assert_eq!(candidate.metadata.title.as_deref(), Some("제목"));
        assert!(candidate.metadata.synopsis.is_none());
        assert!(candidate.cover_url.is_none());
    }

    #[test]
    fn test_title_prefers_english_then_romanised() {
        let map = |pairs: &[(&str, &str)]| -> Localized {
            pairs
                .iter()
                .map(|(language, text)| ((*language).to_owned(), (*text).to_owned()))
                .collect()
        };
        assert_eq!(
            title(
                &map(&[("ja-ro", "Shingeki no Kyojin")]),
                &[map(&[("en", "Attack on Titan")])]
            ),
            Some("Attack on Titan".into())
        );
        assert_eq!(
            title(&map(&[("ja", "ベルセルク"), ("ja-ro", "Berserk")]), &[]),
            Some("Berserk".into())
        );
        assert_eq!(title(&map(&[]), &[]), None);
    }
}
