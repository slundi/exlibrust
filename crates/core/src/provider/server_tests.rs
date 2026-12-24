//! Providers against the scripted local HTTP server of the client tests:
//! the requests they send, and how they read the answers (no network).

use std::time::Duration;

use super::*;
use crate::{
    Error, HttpClient, HttpOptions,
    http::tests::{Server, reply},
};

/// No retries, no cache.
fn client() -> HttpClient {
    let options = HttpOptions {
        timeout: Duration::from_secs(5),
        retries: 0,
        ..HttpOptions::default()
    };
    HttpClient::new(options, None).unwrap()
}

fn text(title: &str) -> SearchQuery {
    SearchQuery::Text {
        title: title.into(),
        author: None,
    }
}

fn isbn() -> SearchQuery {
    SearchQuery::Isbn(Isbn::parse("9780441172719").unwrap())
}

fn http_error(result: Result<Vec<Candidate>>) -> (&'static str, Option<u16>, String) {
    match result {
        Err(Error::Http {
            provider,
            status,
            message,
        }) => (provider, status, message),
        other => panic!("expected an HTTP error, got {other:?}"),
    }
}

#[tokio::test]
async fn test_openlibrary_isbn_lookup_asks_the_books_api() {
    let server = Server::start(vec![reply(
        200,
        include_str!("fixtures/openlibrary_isbn.json"),
    )]);
    let provider = Provider::OpenLibrary(OpenLibrary::with_base(client(), &server.url("")));
    let candidates = provider.search(&isbn()).await.unwrap();
    assert_eq!(candidates[0].metadata.title.as_deref(), Some("Dune"));
    assert_eq!(
        server.seen()[0].line,
        "GET /api/books?bibkeys=ISBN%3A9780441172719&format=json&jscmd=data HTTP/1.1"
    );
}

#[tokio::test]
async fn test_openlibrary_text_search_sends_title_and_author() {
    let server = Server::start(vec![reply(
        200,
        include_str!("fixtures/openlibrary_search.json"),
    )]);
    let provider = OpenLibrary::with_base(client(), &server.url(""));
    let query = SearchQuery::Text {
        title: "Dune".into(),
        author: Some("Frank Herbert".into()),
    };
    let candidates = provider.search(&query).await.unwrap();
    assert_eq!(candidates.len(), 3);
    let line = &server.seen()[0].line;
    assert!(
        line.starts_with("GET /search.json?title=Dune&author=Frank+Herbert&limit=10&fields=key"),
        "{line}"
    );
    // The covers come from the same server in tests.
    assert!(
        candidates[0]
            .cover_url
            .as_deref()
            .unwrap()
            .starts_with(&server.url("/b/id/"))
    );
}

#[tokio::test]
async fn test_openlibrary_comment_falls_back_to_the_work() {
    let server = Server::start(vec![
        reply(
            200,
            r#"{"key": "/books/OL59726263M", "works": [{"key": "/works/OL893414W"}]}"#,
        ),
        reply(200, include_str!("fixtures/openlibrary_work.json")),
    ]);
    let provider = OpenLibrary::with_base(client(), &server.url(""));
    let candidate = Candidate {
        provider: "openlibrary",
        provider_id: "/books/OL59726263M".into(),
        metadata: BookMetadata::default(),
        cover_url: None,
    };
    let comment = provider.comment(&candidate).await.unwrap().unwrap();
    assert!(comment.starts_with("Set on the desert planet"), "{comment}");
    let seen = server.seen();
    assert_eq!(seen[0].line, "GET /books/OL59726263M.json HTTP/1.1");
    assert_eq!(seen[1].line, "GET /works/OL893414W.json HTTP/1.1");
}

#[tokio::test]
async fn test_openlibrary_comment_without_document_is_none() {
    let server = Server::start(vec![reply(404, "{}")]);
    let provider = OpenLibrary::with_base(client(), &server.url(""));
    let mut candidate = Candidate {
        provider: "openlibrary",
        provider_id: "/works/OL1W".into(),
        metadata: BookMetadata::default(),
        cover_url: None,
    };
    assert_eq!(provider.comment(&candidate).await.unwrap(), None);
    // No request: a bad key, a foreign candidate, a synopsis already there.
    candidate.provider_id = "/works/../x".into();
    assert_eq!(provider.comment(&candidate).await.unwrap(), None);
    candidate.provider = "jikan";
    assert_eq!(provider.comment(&candidate).await.unwrap(), None);
    candidate.metadata.synopsis = Some("Known".into());
    assert_eq!(
        provider.comment(&candidate).await.unwrap().as_deref(),
        Some("Known")
    );
    assert_eq!(server.seen().len(), 1);
}

#[tokio::test]
async fn test_google_books_sends_the_key_and_reports_errors() {
    let server = Server::start(vec![
        reply(200, include_str!("fixtures/google_books.json")),
        reply(
            400,
            r#"{"error": {"code": 400, "message": "API key not valid."}}"#,
        ),
    ]);
    let provider = Provider::GoogleBooks(GoogleBooks::with_base(
        client(),
        Some("my-key".into()),
        &server.url(""),
    ));
    let candidates = provider.search(&isbn()).await.unwrap();
    assert_eq!(candidates.len(), 2);
    assert_eq!(
        provider.comment(&candidates[0]).await.unwrap(),
        candidates[0].metadata.synopsis
    );
    assert_eq!(
        server.seen()[0].line,
        "GET /volumes?q=isbn%3A9780441172719&maxResults=10&printType=books&key=my-key HTTP/1.1"
    );

    let (provider_name, status, message) = http_error(provider.search(&text("Dune")).await);
    assert_eq!(provider_name, "googlebooks");
    assert_eq!(status, Some(400));
    assert_eq!(message, "HTTP 400 Bad Request: API key not valid.");
    assert!(!message.contains("my-key"));
}

#[tokio::test]
async fn test_google_books_refusal_without_a_key_suggests_one() {
    let refusal = r#"{"error": {"code": 429, "message": "Quota exceeded."}}"#;
    let server = Server::start(vec![reply(429, refusal), reply(429, refusal)]);
    let keyless = Provider::GoogleBooks(GoogleBooks::with_base(client(), None, &server.url("")));
    let (_, status, message) = http_error(keyless.search(&text("Dune")).await);
    assert_eq!(status, Some(429));
    assert!(
        message.contains("set google_books_key in [online]"),
        "{message}"
    );

    let keyed = Provider::GoogleBooks(GoogleBooks::with_base(
        client(),
        Some("my-key".into()),
        &server.url(""),
    ));
    let (_, _, message) = http_error(keyed.search(&text("Dune")).await);
    assert!(!message.contains("google_books_key"), "{message}");
}

#[tokio::test]
async fn test_comic_vine_searches_volumes_with_the_key() {
    let server = Server::start(vec![
        reply(200, include_str!("fixtures/comic_vine.json")),
        reply(
            401,
            r#"{"error": "Invalid API Key", "status_code": 100, "results": []}"#,
        ),
    ]);
    let provider = ComicVine::with_base(client(), "cv-key", &server.url(""));
    // No ISBN lookup at Comic Vine: no request.
    assert!(provider.search(&isbn()).await.unwrap().is_empty());

    let candidates = provider.search(&text("Watchmen")).await.unwrap();
    assert_eq!(candidates[0].provider_id, "4050-3437");
    assert_eq!(
        provider.comment(&candidates[0]).await.unwrap(),
        candidates[0].metadata.synopsis
    );
    let line = &server.seen()[0].line;
    assert!(
        line.starts_with(
            "GET /search/?api_key=cv-key&format=json&resources=volume&query=Watchmen&limit=10"
        ),
        "{line}"
    );

    let (_, status, message) = http_error(provider.search(&text("Watchmen")).await);
    assert_eq!(status, Some(401));
    assert_eq!(message, "HTTP 401 Unauthorized: Invalid API Key");
}

#[tokio::test]
async fn test_anilist_posts_a_graphql_query() {
    let server = Server::start(vec![
        reply(200, include_str!("fixtures/anilist.json")),
        reply(
            400,
            r#"{"data": null, "errors": [{"message": "Syntax Error", "status": 400}]}"#,
        ),
    ]);
    let provider = Provider::AniList(AniList::with_base(client(), &server.url("/")));
    assert!(provider.search(&isbn()).await.unwrap().is_empty());
    let candidates = provider.search(&text("Berserk")).await.unwrap();
    assert_eq!(candidates[0].provider_id, "30002");
    assert_eq!(
        provider.comment(&candidates[0]).await.unwrap(),
        candidates[0].metadata.synopsis
    );

    let seen = &server.seen()[0];
    assert_eq!(seen.line, "POST / HTTP/1.1");
    assert_eq!(seen.header("content-type"), Some("application/json"));
    let body: serde_json::Value = serde_json::from_slice(&seen.body).unwrap();
    assert_eq!(body["variables"]["search"], "Berserk");
    assert_eq!(body["variables"]["perPage"], 10);
    assert!(body["query"].as_str().unwrap().contains("type: MANGA"));

    let (_, status, message) = http_error(provider.search(&text("Berserk")).await);
    assert_eq!(status, Some(400));
    assert_eq!(message, "HTTP 400 Bad Request: Syntax Error");
}

#[tokio::test]
async fn test_mangadex_includes_authors_and_covers() {
    let server = Server::start(vec![reply(200, include_str!("fixtures/mangadex.json"))]);
    let provider = Provider::MangaDex(MangaDex::with_base(client(), &server.url("")));
    assert!(provider.search(&isbn()).await.unwrap().is_empty());
    let candidates = provider.search(&text("Berserk")).await.unwrap();
    assert_eq!(candidates.len(), 2);
    assert_eq!(
        provider.comment(&candidates[0]).await.unwrap(),
        candidates[0].metadata.synopsis
    );
    assert_eq!(
        server.seen()[0].line,
        "GET /manga?title=Berserk&limit=10&includes%5B%5D=author&includes%5B%5D=artist\
         &includes%5B%5D=cover_art&order%5Brelevance%5D=desc HTTP/1.1"
    );
}

#[tokio::test]
async fn test_jikan_searches_by_title() {
    let server = Server::start(vec![
        reply(200, include_str!("fixtures/jikan.json")),
        reply(
            400,
            r#"{"status": 400, "type": "ValidationException", "message": "Invalid limit"}"#,
        ),
    ]);
    let provider = Provider::Jikan(Jikan::with_base(client(), &server.url("")));
    assert!(provider.search(&isbn()).await.unwrap().is_empty());
    let candidates = provider.search(&text("Berserk")).await.unwrap();
    assert_eq!(candidates[0].provider_id, "2");
    assert_eq!(
        provider.comment(&candidates[0]).await.unwrap(),
        candidates[0].metadata.synopsis
    );
    assert_eq!(
        server.seen()[0].line,
        "GET /manga?q=Berserk&limit=10 HTTP/1.1"
    );
    let (_, _, message) = http_error(provider.search(&text("Berserk")).await);
    assert_eq!(message, "HTTP 400 Bad Request: Invalid limit");
}

/// A 1×1 PNG.
fn png() -> Vec<u8> {
    let mut data = Vec::new();
    image::DynamicImage::new_rgb8(1, 1)
        .write_to(
            &mut std::io::Cursor::new(&mut data),
            image::ImageFormat::Png,
        )
        .unwrap();
    data
}

#[tokio::test]
async fn test_covers_are_downloaded_and_checked() {
    let mut image = reply(200, "");
    image.body = png();
    let server = Server::start(vec![
        image,
        reply(200, "<html>not an image</html>"),
        reply(404, ""),
    ]);
    let client = client();
    let providers = [
        Provider::OpenLibrary(OpenLibrary::with_base(client.clone(), &server.url(""))),
        Provider::GoogleBooks(GoogleBooks::with_base(
            client.clone(),
            None,
            &server.url(""),
        )),
        Provider::ComicVine(ComicVine::with_base(client.clone(), "k", &server.url(""))),
    ];
    let mut candidate = Candidate {
        provider: "openlibrary",
        provider_id: "/works/OL1W".into(),
        metadata: BookMetadata::default(),
        cover_url: Some(server.url("/cover.png")),
    };
    let cover = providers[0].cover(&candidate).await.unwrap().unwrap();
    assert_eq!(cover.media_type, "image/png");
    assert_eq!(cover.data, png());
    match providers[1].cover(&candidate).await {
        Err(Error::Provider { provider, message }) => {
            assert_eq!(provider, "googlebooks");
            assert_eq!(message, "the cover is not an image");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(providers[2].cover(&candidate).await.unwrap(), None);
    assert_eq!(server.seen().len(), 3);

    // No address, no request.
    candidate.cover_url = None;
    let others = [
        Provider::AniList(AniList::with_base(client.clone(), &server.url(""))),
        Provider::MangaDex(MangaDex::with_base(client.clone(), &server.url(""))),
        Provider::Jikan(Jikan::with_base(client.clone(), &server.url(""))),
    ];
    for provider in providers.iter().chain(&others) {
        assert_eq!(provider.cover(&candidate).await.unwrap(), None);
    }
}

#[tokio::test]
async fn test_specialist_covers_are_downloaded() {
    let replies = (0..3)
        .map(|_| {
            let mut image = reply(200, "");
            image.body = png();
            image
        })
        .collect();
    let server = Server::start(replies);
    let client = client();
    let candidate = Candidate {
        provider: "anilist",
        provider_id: "1".into(),
        metadata: BookMetadata::default(),
        cover_url: Some(server.url("/cover.png")),
    };
    for provider in [
        Provider::AniList(AniList::with_base(client.clone(), &server.url(""))),
        Provider::MangaDex(MangaDex::with_base(client.clone(), &server.url(""))),
        Provider::Jikan(Jikan::with_base(client.clone(), &server.url(""))),
    ] {
        let cover = provider.cover(&candidate).await.unwrap().unwrap();
        assert_eq!(cover.media_type, "image/png", "{}", provider.name());
    }
}
