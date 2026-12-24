//! Google Books: books by ISBN or by title and author. The key is optional,
//! but the keyless quota is shared by every user and often used up.

use std::time::Duration;

use serde::Deserialize;

use super::{
    Candidate, CommentProvider, CoverProvider, SearchProvider, SearchQuery,
    common::{LIMIT, MAX_TAGS, check, clean, decode, distinct, download_cover},
};
use crate::{
    BookMetadata, Cover, Error, HttpClient, Isbn, MediaKind, Result,
    http::{HttpRequest, Service},
    metadata::parse_year,
};

const SERVICE: Service = Service {
    name: GoogleBooks::NAME,
    interval: Duration::from_secs(1),
};
const BASE: &str = "https://www.googleapis.com/books/v1";

/// The Google Books provider.
#[derive(Debug, Clone)]
pub struct GoogleBooks {
    client: HttpClient,
    key: Option<String>,
    base: String,
}

impl GoogleBooks {
    /// Name of the provider in candidates and errors.
    pub const NAME: &'static str = "googlebooks";

    /// The provider, sending its requests through `client`, with the API
    /// `key` when there is one.
    #[must_use]
    pub fn new(client: HttpClient, key: Option<String>) -> Self {
        Self {
            client,
            key,
            base: BASE.to_owned(),
        }
    }

    /// The provider asking `base` (tests).
    #[cfg(test)]
    pub(crate) fn with_base(client: HttpClient, key: Option<String>, base: &str) -> Self {
        Self {
            client,
            key,
            base: base.to_owned(),
        }
    }
}

/// Added to a refusal without a key: the keyless quota is likely used up.
const KEYLESS_HINT: &str =
    "the keyless quota is shared by every user: set google_books_key in [online]";

impl GoogleBooks {
    /// `error` with [`KEYLESS_HINT`] when it is a refusal (403, 429) of a
    /// request sent without a key.
    fn keyless_hint(&self, error: Error) -> Error {
        match error {
            Error::Http {
                provider,
                status: Some(status @ (403 | 429)),
                message,
            } if self.key.is_none() => Error::Http {
                provider,
                status: Some(status),
                message: format!("{message} ({KEYLESS_HINT})"),
            },
            other => other,
        }
    }
}

impl SearchProvider for GoogleBooks {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn supports(&self, _kind: MediaKind) -> bool {
        true
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<Candidate>> {
        let mut request = HttpRequest::get(SERVICE, &format!("{}/volumes", self.base))?
            .query("q", &terms(query))
            .query("maxResults", &LIMIT.to_string())
            .query("printType", "books");
        if let Some(key) = &self.key {
            request = request.query("key", key);
        }
        let response = self
            .client
            .send(&request)
            .await
            .and_then(|response| check(Self::NAME, response, error_message))
            .map_err(|error| self.keyless_hint(error))?;
        let candidates = parse_volumes(&response.body)?;
        log::debug!("{}: {} candidates", Self::NAME, candidates.len());
        Ok(candidates)
    }
}

impl CommentProvider for GoogleBooks {
    /// The description comes with the search.
    async fn comment(&self, candidate: &Candidate) -> Result<Option<String>> {
        Ok(candidate.metadata.synopsis.clone())
    }
}

impl CoverProvider for GoogleBooks {
    async fn cover(&self, candidate: &Candidate) -> Result<Option<Cover>> {
        match &candidate.cover_url {
            Some(url) => download_cover(&self.client, SERVICE, url).await,
            None => Ok(None),
        }
    }
}

/// The `q` parameter: `isbn:…`, or `intitle:"…" inauthor:"…"`.
fn terms(query: &SearchQuery) -> String {
    let quoted = |text: &str| text.replace('"', " ").trim().to_owned();
    match query {
        SearchQuery::Isbn(isbn) => format!("isbn:{}", isbn.as_isbn13()),
        SearchQuery::Text { title, author } => {
            let mut terms = format!("intitle:\"{}\"", quoted(title));
            if let Some(author) = author {
                terms.push_str(&format!(" inauthor:\"{}\"", quoted(author)));
            }
            terms
        }
    }
}

/// `error.message` of an error answer.
fn error_message(body: &[u8]) -> Option<String> {
    #[derive(Deserialize)]
    struct Answer {
        error: Detail,
    }
    #[derive(Deserialize)]
    struct Detail {
        message: String,
    }
    serde_json::from_slice::<Answer>(body)
        .ok()
        .map(|answer| answer.error.message)
}

/// Answer of `/volumes`.
fn parse_volumes(body: &[u8]) -> Result<Vec<Candidate>> {
    let answer: Volumes = decode(GoogleBooks::NAME, body)?;
    Ok(answer
        .items
        .into_iter()
        .map(|volume| {
            let info = volume.volume_info;
            let isbn = ["ISBN_13", "ISBN_10"].iter().find_map(|kind| {
                info.industry_identifiers
                    .iter()
                    .filter(|identifier| identifier.kind == *kind)
                    .find_map(|identifier| Isbn::parse(&identifier.identifier).ok())
            });
            Candidate {
                provider: GoogleBooks::NAME,
                provider_id: volume.id,
                cover_url: info
                    .image_links
                    .and_then(|links| links.thumbnail.or(links.small_thumbnail))
                    .map(|url| cover_url(&url)),
                metadata: BookMetadata {
                    title: info.title.and_then(clean),
                    authors: distinct(info.authors, usize::MAX),
                    synopsis: info.description.and_then(clean),
                    isbn,
                    language: info.language.and_then(clean),
                    publisher: info.publisher.and_then(clean),
                    tags: distinct(info.categories, MAX_TAGS),
                    year: info.published_date.as_deref().and_then(parse_year),
                    ..BookMetadata::default()
                },
            }
        })
        .collect())
}

/// The thumbnail over https, without the page-curl effect.
fn cover_url(thumbnail: &str) -> String {
    let url = thumbnail.replace("&edge=curl", "");
    match url.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => url,
    }
}

#[derive(Deserialize)]
struct Volumes {
    #[serde(default)]
    items: Vec<Volume>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Volume {
    id: String,
    volume_info: VolumeInfo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VolumeInfo {
    title: Option<String>,
    #[serde(default)]
    authors: Vec<String>,
    publisher: Option<String>,
    published_date: Option<String>,
    description: Option<String>,
    #[serde(default)]
    industry_identifiers: Vec<Identifier>,
    #[serde(default)]
    categories: Vec<String>,
    language: Option<String>,
    image_links: Option<ImageLinks>,
}

#[derive(Deserialize)]
struct Identifier {
    #[serde(rename = "type")]
    kind: String,
    identifier: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImageLinks {
    thumbnail: Option<String>,
    small_thumbnail: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = include_str!("fixtures/google_books.json");

    #[test]
    fn test_parse_volumes_reads_every_field() {
        let candidates = parse_volumes(ANSWER.as_bytes()).unwrap();
        assert_eq!(candidates.len(), 2);
        let dune = &candidates[0];
        assert_eq!(dune.provider, "googlebooks");
        assert_eq!(dune.provider_id, "B1hSG45JCX4C");
        assert_eq!(
            dune.cover_url.as_deref(),
            Some(
                "https://books.google.com/books/content?id=B1hSG45JCX4C&printsec=frontcover\
                 &img=1&zoom=1&source=gbs_api"
            )
        );
        let metadata = &dune.metadata;
        assert_eq!(metadata.title.as_deref(), Some("Dune"));
        assert_eq!(metadata.authors, ["Frank Herbert"]);
        assert_eq!(metadata.isbn, Some(Isbn::parse("9780441172719").unwrap()));
        assert_eq!(metadata.language.as_deref(), Some("en"));
        assert_eq!(metadata.publisher.as_deref(), Some("Penguin"));
        assert_eq!(metadata.tags, ["Fiction"]);
        assert_eq!(metadata.year, Some(2005));
        assert!(
            metadata
                .synopsis
                .as_deref()
                .unwrap()
                .contains("<b>Arrakis</b>")
        );

        let bare = &candidates[1].metadata;
        assert_eq!(bare.title.as_deref(), Some("Dune"));
        assert!(bare.isbn.is_none());
        assert_eq!(bare.year, Some(1965));
        assert!(candidates[1].cover_url.is_none());
    }

    #[test]
    fn test_parse_volumes_without_items_returns_nothing() {
        assert!(
            parse_volumes(br#"{"kind": "books#volumes", "totalItems": 0}"#)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn test_terms_quote_titles_and_authors() {
        let isbn = SearchQuery::Isbn(Isbn::parse("0441172717").unwrap());
        assert_eq!(terms(&isbn), "isbn:9780441172719");
        let text = SearchQuery::Text {
            title: "The \"Dune\" saga".into(),
            author: Some("Frank Herbert".into()),
        };
        assert_eq!(
            terms(&text),
            "intitle:\"The  Dune  saga\" inauthor:\"Frank Herbert\""
        );
    }

    #[test]
    fn test_error_message_reads_google_errors() {
        let body = br#"{"error": {"code": 400, "message": "API key not valid."}}"#;
        assert_eq!(error_message(body).as_deref(), Some("API key not valid."));
        assert_eq!(error_message(b"oops"), None);
    }

    #[test]
    fn test_cover_url_uses_https_without_curl() {
        assert_eq!(
            cover_url("http://books.google.com/x?id=1&edge=curl&zoom=1"),
            "https://books.google.com/x?id=1&zoom=1"
        );
        assert_eq!(cover_url("https://a.example/c"), "https://a.example/c");
    }
}
