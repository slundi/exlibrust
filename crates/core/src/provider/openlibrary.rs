//! OpenLibrary (openlibrary.org): books by ISBN or by title and author; no
//! key. Text searches return works (every edition at once), so their
//! publisher, language and ISBN are left out.

use std::{collections::HashMap, time::Duration};

use serde::Deserialize;

use super::{
    Candidate, CommentProvider, CoverProvider, SearchProvider, SearchQuery,
    common::{LIMIT, MAX_TAGS, check, clean, decode, distinct, download_cover, first_clean},
};
use crate::{
    BookMetadata, Cover, HttpClient, Isbn, MediaKind, Result,
    http::{HttpRequest, Service},
    metadata::parse_year,
};

const SERVICE: Service = Service {
    name: OpenLibrary::NAME,
    interval: Duration::from_secs(1),
};
const BASE: &str = "https://openlibrary.org";
const COVERS: &str = "https://covers.openlibrary.org";
/// Fields asked from `search.json` (the default set is much larger).
const SEARCH_FIELDS: &str =
    "key,title,author_name,first_publish_year,subject,cover_i,series_name,series_position";

/// The OpenLibrary provider.
///
/// # Examples
///
/// ```no_run
/// use exlibrust_core::{HttpClient, HttpOptions, Isbn, SearchProvider, SearchQuery};
/// use exlibrust_core::provider::OpenLibrary;
///
/// # async fn lookup() -> exlibrust_core::Result<()> {
/// let provider = OpenLibrary::new(HttpClient::new(HttpOptions::default(), None)?);
/// let query = SearchQuery::Isbn(Isbn::parse("9780441172719")?);
/// for candidate in provider.search(&query).await? {
///     println!("{:?}", candidate.metadata.title);
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct OpenLibrary {
    client: HttpClient,
    base: String,
    covers: String,
}

impl OpenLibrary {
    /// Name of the provider in candidates and errors.
    pub const NAME: &'static str = "openlibrary";

    /// The provider, sending its requests through `client`.
    #[must_use]
    pub fn new(client: HttpClient) -> Self {
        Self {
            client,
            base: BASE.to_owned(),
            covers: COVERS.to_owned(),
        }
    }

    /// The provider asking `base` for everything (tests).
    #[cfg(test)]
    pub(crate) fn with_base(client: HttpClient, base: &str) -> Self {
        Self {
            client,
            base: base.to_owned(),
            covers: base.to_owned(),
        }
    }

    /// The JSON document at `path` (`/works/…`, `/books/…`), `None` when
    /// OpenLibrary does not know it.
    async fn document(&self, path: &str) -> Result<Option<Document>> {
        let request = HttpRequest::get(SERVICE, &format!("{}{path}.json", self.base))?;
        let response = self.client.send(&request).await?;
        if response.status == 404 {
            return Ok(None);
        }
        let response = check(Self::NAME, response, |_| None)?;
        decode(Self::NAME, &response.body).map(Some)
    }
}

impl SearchProvider for OpenLibrary {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn supports(&self, _kind: MediaKind) -> bool {
        true
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<Candidate>> {
        let request = match query {
            SearchQuery::Isbn(isbn) => {
                HttpRequest::get(SERVICE, &format!("{}/api/books", self.base))?
                    .query("bibkeys", &format!("ISBN:{}", isbn.as_isbn13()))
                    .query("format", "json")
                    .query("jscmd", "data")
            }
            SearchQuery::Text { title, author } => {
                let mut request = HttpRequest::get(SERVICE, &format!("{}/search.json", self.base))?
                    .query("title", title);
                if let Some(author) = author {
                    request = request.query("author", author);
                }
                request
                    .query("limit", &LIMIT.to_string())
                    .query("fields", SEARCH_FIELDS)
            }
        };
        let response = check(Self::NAME, self.client.send(&request).await?, |_| None)?;
        let candidates = match query {
            SearchQuery::Isbn(isbn) => parse_books(&response.body, isbn)?,
            SearchQuery::Text { .. } => parse_search(&response.body, &self.covers)?,
        };
        log::debug!("{}: {} candidates", Self::NAME, candidates.len());
        Ok(candidates)
    }
}

impl CommentProvider for OpenLibrary {
    /// Reads the description of the work, or of the edition found by ISBN
    /// (then of its work when the edition has none).
    async fn comment(&self, candidate: &Candidate) -> Result<Option<String>> {
        if candidate.metadata.synopsis.is_some() || candidate.provider != Self::NAME {
            return Ok(candidate.metadata.synopsis.clone());
        }
        let Some(path) = document_path(&candidate.provider_id) else {
            return Ok(None);
        };
        let Some(document) = self.document(path).await? else {
            return Ok(None);
        };
        if let Some(description) = document.description.and_then(Text::into_clean) {
            return Ok(Some(description));
        }
        let work = document
            .works
            .iter()
            .find_map(|work| document_path(&work.key).filter(|path| path.starts_with("/works/")));
        match work {
            Some(work) if work != path => Ok(self
                .document(work)
                .await?
                .and_then(|work| work.description)
                .and_then(Text::into_clean)),
            _ => Ok(None),
        }
    }
}

impl CoverProvider for OpenLibrary {
    async fn cover(&self, candidate: &Candidate) -> Result<Option<Cover>> {
        match &candidate.cover_url {
            Some(url) => download_cover(&self.client, SERVICE, url).await,
            None => Ok(None),
        }
    }
}

/// `/works/OL…W` or `/books/OL…M` when `key` is one (it becomes part of an
/// address).
fn document_path(key: &str) -> Option<&str> {
    let id = key
        .strip_prefix("/works/")
        .or_else(|| key.strip_prefix("/books/"))?;
    (id.starts_with("OL") && id.bytes().all(|byte| byte.is_ascii_alphanumeric())).then_some(key)
}

/// Answer of `/api/books?jscmd=data`: one entry per known ISBN.
fn parse_books(body: &[u8], isbn: &Isbn) -> Result<Vec<Candidate>> {
    let editions: HashMap<String, Edition> = decode(OpenLibrary::NAME, body)?;
    Ok(editions
        .into_values()
        .map(|edition| Candidate {
            provider: OpenLibrary::NAME,
            provider_id: edition.key,
            cover_url: edition.cover.and_then(|cover| cover.large.or(cover.medium)),
            metadata: BookMetadata {
                title: edition.title.and_then(clean),
                authors: distinct(
                    edition.authors.into_iter().map(|author| author.name),
                    usize::MAX,
                ),
                isbn: Some(isbn.clone()),
                publisher: first_clean(edition.publishers.into_iter().map(|named| named.name)),
                tags: tags(edition.subjects.into_iter().map(|subject| subject.name)),
                year: edition.publish_date.as_deref().and_then(publish_year),
                ..BookMetadata::default()
            },
        })
        .collect())
}

/// Answer of `search.json`: works, best match first.
fn parse_search(body: &[u8], covers: &str) -> Result<Vec<Candidate>> {
    let answer: SearchAnswer = decode(OpenLibrary::NAME, body)?;
    Ok(answer
        .docs
        .into_iter()
        .map(|work| {
            let series = first_clean(&work.series_name);
            let series_index = series
                .as_ref()
                .and_then(|_| work.series_position.first())
                .and_then(|position| super::common::series_index(position));
            Candidate {
                provider: OpenLibrary::NAME,
                provider_id: work.key,
                cover_url: work
                    .cover_i
                    .filter(|id| *id > 0)
                    .map(|id| format!("{covers}/b/id/{id}-L.jpg?default=false")),
                metadata: BookMetadata {
                    title: work.title.and_then(clean),
                    authors: distinct(work.author_name, usize::MAX),
                    series,
                    series_index,
                    tags: tags(work.subject),
                    year: work.first_publish_year,
                    ..BookMetadata::default()
                },
            }
        })
        .collect())
}

/// Subjects as tags, without OpenLibrary's machine tags
/// (`nyt:…`, `award:…`).
fn tags(subjects: impl IntoIterator<Item = String>) -> Vec<String> {
    distinct(
        subjects
            .into_iter()
            .filter(|subject| !subject.contains(':')),
        MAX_TAGS,
    )
}

/// The year of `2020`, `March 2020`, `Mar 05, 2020`, `2020-03-05`.
fn publish_year(date: &str) -> Option<i32> {
    parse_year(date).or_else(|| {
        date.split(|character: char| !character.is_ascii_digit())
            .find(|part| part.len() == 4)
            .and_then(parse_year)
    })
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct CoverLinks {
    large: Option<String>,
    medium: Option<String>,
}

#[derive(Deserialize)]
struct Edition {
    key: String,
    title: Option<String>,
    #[serde(default)]
    authors: Vec<Named>,
    #[serde(default)]
    publishers: Vec<Named>,
    publish_date: Option<String>,
    #[serde(default)]
    subjects: Vec<Named>,
    cover: Option<CoverLinks>,
}

#[derive(Deserialize)]
struct SearchAnswer {
    #[serde(default)]
    docs: Vec<Work>,
}

#[derive(Deserialize)]
struct Work {
    key: String,
    title: Option<String>,
    #[serde(default)]
    author_name: Vec<String>,
    first_publish_year: Option<i32>,
    #[serde(default)]
    subject: Vec<String>,
    cover_i: Option<i64>,
    #[serde(default)]
    series_name: Vec<String>,
    #[serde(default)]
    series_position: Vec<String>,
}

/// A work or an edition read for its description.
#[derive(Deserialize)]
struct Document {
    description: Option<Text>,
    #[serde(default)]
    works: Vec<Key>,
}

#[derive(Deserialize)]
struct Key {
    key: String,
}

/// OpenLibrary writes texts either bare or as `{"type": "/type/text",
/// "value": …}`.
#[derive(Deserialize)]
#[serde(untagged)]
enum Text {
    Plain(String),
    Typed { value: String },
}

impl Text {
    fn into_clean(self) -> Option<String> {
        match self {
            Self::Plain(text) | Self::Typed { value: text } => clean(text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ISBN_ANSWER: &str = include_str!("fixtures/openlibrary_isbn.json");
    const SEARCH_ANSWER: &str = include_str!("fixtures/openlibrary_search.json");
    const WORK_ANSWER: &str = include_str!("fixtures/openlibrary_work.json");

    #[test]
    fn test_parse_books_reads_the_edition() {
        let isbn = Isbn::parse("9780441172719").unwrap();
        let candidates = parse_books(ISBN_ANSWER.as_bytes(), &isbn).unwrap();
        assert_eq!(candidates.len(), 1);
        let dune = &candidates[0];
        assert_eq!(dune.provider, "openlibrary");
        assert_eq!(dune.provider_id, "/books/OL59726263M");
        assert_eq!(
            dune.cover_url.as_deref(),
            Some("https://covers.openlibrary.org/b/id/15110282-L.jpg")
        );
        let metadata = &dune.metadata;
        assert_eq!(metadata.title.as_deref(), Some("Dune"));
        assert_eq!(metadata.authors, ["Frank Herbert"]);
        assert_eq!(metadata.isbn, Some(isbn));
        assert_eq!(metadata.publisher.as_deref(), Some("Ace"));
        assert_eq!(metadata.year, Some(2020));
        assert!(metadata.tags.contains(&"Science fiction".to_owned()));
        assert!(
            metadata.tags.iter().all(|tag| !tag.contains(':')),
            "{:?}",
            metadata.tags
        );
        assert!(metadata.synopsis.is_none());
    }

    #[test]
    fn test_parse_books_unknown_isbn_returns_nothing() {
        let isbn = Isbn::parse("9780306406157").unwrap();
        assert!(parse_books(b"{}", &isbn).unwrap().is_empty());
        assert!(parse_books(b"[]", &isbn).is_err());
    }

    #[test]
    fn test_parse_search_reads_works_and_series() {
        let candidates = parse_search(SEARCH_ANSWER.as_bytes(), "https://covers.example").unwrap();
        assert_eq!(candidates.len(), 3);
        let dune = &candidates[0];
        assert_eq!(dune.provider_id, "/works/OL893414W");
        assert_eq!(
            dune.cover_url.as_deref(),
            Some("https://covers.example/b/id/11481354-L.jpg?default=false")
        );
        assert_eq!(dune.metadata.title.as_deref(), Some("Dune"));
        assert_eq!(dune.metadata.authors, ["Frank Herbert"]);
        assert_eq!(dune.metadata.series.as_deref(), Some("Dune"));
        assert_eq!(dune.metadata.series_index, Some(1.0));
        assert_eq!(dune.metadata.year, Some(1965));
        assert!(dune.metadata.publisher.is_none());
        assert!(dune.metadata.language.is_none());
        assert!(dune.metadata.isbn.is_none());
        assert_eq!(candidates[1].metadata.series_index, Some(2.0));

        let bare = &candidates[2];
        assert_eq!(bare.metadata.title.as_deref(), Some("Untitled draft"));
        assert!(bare.metadata.authors.is_empty());
        assert!(bare.cover_url.is_none());
        assert!(bare.metadata.series.is_none());
    }

    #[test]
    fn test_document_path_accepts_openlibrary_keys_only() {
        assert_eq!(document_path("/works/OL893414W"), Some("/works/OL893414W"));
        assert_eq!(document_path("/books/OL1M"), Some("/books/OL1M"));
        for key in [
            "/works/../admin",
            "/authors/OL1A",
            "/works/",
            "OL1W",
            "/books/OL1M?x=1",
        ] {
            assert_eq!(document_path(key), None, "{key}");
        }
    }

    #[test]
    fn test_descriptions_come_bare_or_typed() {
        let work: Document = decode("openlibrary", WORK_ANSWER.as_bytes()).unwrap();
        let description = work.description.and_then(Text::into_clean).unwrap();
        assert!(description.starts_with("Set on the desert planet Arrakis"));
        let typed: Document = decode(
            "openlibrary",
            br#"{"description": {"type": "/type/text", "value": " Hi "}}"#,
        )
        .unwrap();
        assert_eq!(
            typed.description.and_then(Text::into_clean).as_deref(),
            Some("Hi")
        );
        let edition: Document = decode(
            "openlibrary",
            br#"{"works": [{"key": "/works/OL893414W"}], "description": null}"#,
        )
        .unwrap();
        assert!(edition.description.is_none());
        assert_eq!(edition.works[0].key, "/works/OL893414W");
    }

    #[test]
    fn test_publish_year_reads_free_form_dates() {
        for (date, year) in [
            ("2020", Some(2020)),
            ("March 2020", Some(2020)),
            ("Mar 05, 2020", Some(2020)),
            ("2020-03-05", Some(2020)),
            ("n.d.", None),
            ("", None),
        ] {
            assert_eq!(publish_year(date), year, "{date:?}");
        }
    }
}
