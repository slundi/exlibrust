//! Client tests against a scripted local HTTP/1.1 server (std only, no
//! network access).

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
};

use super::*;

/// What the server answers to one connection.
pub(crate) struct Reply {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(&'static str, String)>,
    pub(crate) body: Vec<u8>,
    /// Waits this long before answering (timeouts).
    delay: Duration,
}

/// Status of a reply that closes the connection without answering.
const HANG_UP: u16 = 0;

pub(crate) fn reply(status: u16, body: &str) -> Reply {
    Reply {
        status,
        headers: Vec::new(),
        body: body.as_bytes().to_vec(),
        delay: Duration::ZERO,
    }
}

/// A request as the server saw it.
#[derive(Debug, Clone)]
pub(crate) struct Seen {
    pub(crate) line: String,
    headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
}

impl Seen {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// Answers one connection per reply, in order, then stops listening.
pub(crate) struct Server {
    address: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    pub(crate) fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        thread::spawn(move || {
            for reply in replies {
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                answer(stream, &reply, &log);
            }
        });
        Self { address, seen }
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{path}", self.address)
    }

    pub(crate) fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

/// Reads one request, records it (before answering, so the client never
/// sees an answer to an unrecorded request), then answers.
fn answer(stream: TcpStream, reply: &Reply, log: &Mutex<Vec<Seen>>) -> Option<()> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut headers = Vec::new();
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        let (name, value) = header.split_once(':')?;
        headers.push((name.trim().to_owned(), value.trim().to_owned()));
    }
    let length = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    log.lock().ok()?.push(Seen {
        line: line.trim_end().to_owned(),
        headers,
        body,
    });
    thread::sleep(reply.delay);
    if reply.status == HANG_UP {
        return Some(());
    }
    let mut response = format!(
        "HTTP/1.1 {} X\r\ncontent-length: {}\r\nconnection: close\r\n",
        reply.status,
        reply.body.len()
    );
    for (name, value) in &reply.headers {
        response.push_str(&format!("{name}: {value}\r\n"));
    }
    response.push_str("\r\n");
    let mut stream = stream;
    // The client may have given up (timeout): the request was still seen.
    drop(
        stream
            .write_all(response.as_bytes())
            .and_then(|()| stream.write_all(&reply.body)),
    );
    Some(())
}

const BOOKS: Service = Service {
    name: "books",
    interval: Duration::ZERO,
};

/// Fast retries, no cache.
fn options() -> HttpOptions {
    HttpOptions {
        timeout: Duration::from_secs(5),
        backoff: Duration::from_millis(1),
        max_backoff: Duration::from_millis(50),
        ..HttpOptions::default()
    }
}

fn cache_folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("exlibrust-http-{name}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&folder));
    folder
}

fn http_error(result: Result<HttpResponse>) -> (Option<u16>, String) {
    match result {
        Err(Error::Http {
            provider: "books",
            status,
            message,
        }) => (status, message),
        other => panic!("expected an HTTP error, got {other:?}"),
    }
}

#[tokio::test]
async fn test_answers_are_fetched_once_then_cached() {
    let server = Server::start(vec![reply(200, "{\"title\":\"Dune\"}")]);
    let folder = cache_folder("cached");
    let client = HttpClient::new(options(), Some(ResponseCache::new(&folder))).unwrap();
    assert_eq!(client.options().retries, 3);
    assert_eq!(client.cache().unwrap().root(), folder);
    let request = HttpRequest::get(BOOKS, &server.url("/isbn"))
        .unwrap()
        .query("q", "dune");

    let first = client.send(&request).await.unwrap();
    assert_eq!(first.status, 200);
    assert_eq!(first.body, b"{\"title\":\"Dune\"}");
    assert_eq!(first.origin, Origin::Network);
    // The server has stopped: the answer comes from the cache.
    let second = client.clone().send(&request).await.unwrap();
    assert_eq!(second.origin, Origin::Cache);
    assert_eq!(second.body, first.body);

    let seen = server.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].line, "GET /isbn?q=dune HTTP/1.1");
    assert_eq!(seen[0].header("user-agent"), Some(USER_AGENT));
    assert!(USER_AGENT.starts_with("exlibrust/"));
    std::fs::remove_dir_all(folder).unwrap();
}

#[tokio::test]
async fn test_rate_limits_and_server_errors_are_retried() {
    let mut limited = reply(429, "slow down");
    limited.headers.push(("retry-after", "0".into()));
    let server = Server::start(vec![limited, reply(503, ""), reply(200, "ok")]);
    let client = HttpClient::new(options(), None).unwrap();
    let request = HttpRequest::get(BOOKS, &server.url("/")).unwrap();
    let response = client.send(&request).await.unwrap();
    assert_eq!(response.body, b"ok");
    assert_eq!(server.seen().len(), 3);
}

#[tokio::test]
async fn test_retries_end_with_the_last_status() {
    let server = Server::start(vec![reply(503, ""), reply(502, "")]);
    let client = HttpClient::new(
        HttpOptions {
            retries: 1,
            ..options()
        },
        None,
    )
    .unwrap();
    let request = HttpRequest::get(BOOKS, &server.url("/")).unwrap();
    let (status, message) = http_error(client.send(&request).await);
    assert_eq!(status, Some(502));
    assert_eq!(message, "HTTP 502 Bad Gateway (2 attempts)");

    let server = Server::start(vec![reply(500, "")]);
    let client = HttpClient::new(
        HttpOptions {
            retries: 0,
            ..options()
        },
        None,
    )
    .unwrap();
    let request = HttpRequest::get(BOOKS, &server.url("/")).unwrap();
    let (_, message) = http_error(client.send(&request).await);
    assert_eq!(message, "HTTP 500 Internal Server Error (1 attempt)");
}

#[tokio::test]
async fn test_a_long_retry_after_is_not_waited_for() {
    let mut limited = reply(429, "");
    limited.headers.push(("Retry-After", "3600".into()));
    let server = Server::start(vec![limited]);
    let client = HttpClient::new(options(), None).unwrap();
    let request = HttpRequest::get(BOOKS, &server.url("/")).unwrap();
    let (status, message) = http_error(client.send(&request).await);
    assert_eq!(status, Some(429));
    assert_eq!(message, "HTTP 429 Too Many Requests, retry in 3600 s");
    assert_eq!(server.seen().len(), 1);
}

#[tokio::test]
async fn test_client_errors_are_returned_and_not_cached() {
    let server = Server::start(vec![reply(404, "no such book"), reply(404, "")]);
    let folder = cache_folder("not-found");
    let client = HttpClient::new(options(), Some(ResponseCache::new(&folder))).unwrap();
    let request = HttpRequest::get(BOOKS, &server.url("/isbn/0")).unwrap();
    let response = client.send(&request).await.unwrap();
    assert_eq!(response.status, 404);
    assert_eq!(response.body, b"no such book");
    assert!(response.clone().require_success("books").is_err());
    assert_eq!(client.send(&request).await.unwrap().origin, Origin::Network);
    assert_eq!(server.seen().len(), 2, "404 is asked again, not retried");
    assert!(!folder.exists());
}

#[tokio::test]
async fn test_an_older_answer_is_used_when_the_provider_fails() {
    let server = Server::start(vec![reply(200, "v1"), reply(500, ""), reply(500, "")]);
    let folder = cache_folder("stale");
    let client = HttpClient::new(
        HttpOptions {
            retries: 1,
            cache_ttl: Duration::ZERO,
            ..options()
        },
        Some(ResponseCache::new(&folder)),
    )
    .unwrap();
    let request = HttpRequest::get(BOOKS, &server.url("/")).unwrap();
    assert_eq!(client.send(&request).await.unwrap().origin, Origin::Network);
    let stale = client.send(&request).await.unwrap();
    assert_eq!(stale.origin, Origin::Stale);
    assert_eq!(stale.body, b"v1");
    assert_eq!(server.seen().len(), 3);
    std::fs::remove_dir_all(folder).unwrap();
}

#[tokio::test]
async fn test_offline_mode_answers_from_the_cache_only() {
    let folder = cache_folder("offline");
    let cache = ResponseCache::new(&folder);
    let offline = HttpOptions {
        offline: true,
        cache_ttl: Duration::ZERO,
        ..options()
    };
    // Nothing listens on this address: going online would fail differently.
    let request = HttpRequest::get(BOOKS, "http://127.0.0.1:9/search").unwrap();
    let client = HttpClient::new(offline, Some(cache.clone())).unwrap();
    assert!(matches!(
        client.send(&request).await,
        Err(Error::Offline("books"))
    ));
    let without_cache = HttpClient::new(offline, None).unwrap();
    assert!(matches!(
        without_cache.send(&request).await,
        Err(Error::Offline("books"))
    ));

    cache
        .put("books", request.cache_key(), 200, b"old")
        .unwrap();
    let response = client.send(&request).await.unwrap();
    assert_eq!(
        (response.origin, response.body),
        (Origin::Stale, b"old".to_vec())
    );
    // Uncached requests skip the cache, even offline.
    assert!(matches!(
        client.send(&request.clone().uncached()).await,
        Err(Error::Offline("books"))
    ));
    std::fs::remove_dir_all(folder).unwrap();
}

#[tokio::test]
async fn test_posts_send_their_body_and_are_cached_by_it() {
    let server = Server::start(vec![reply(200, "first"), reply(200, "second")]);
    let folder = cache_folder("post");
    let client = HttpClient::new(options(), Some(ResponseCache::new(&folder))).unwrap();
    let query = |body: &str| {
        HttpRequest::post(BOOKS, &server.url("/graphql"), "application/json", body)
            .unwrap()
            .header("Accept", "application/json")
    };
    assert_eq!(
        client.send(&query("{\"id\":1}")).await.unwrap().body,
        b"first"
    );
    assert_eq!(
        client.send(&query("{\"id\":2}")).await.unwrap().body,
        b"second"
    );
    let again = client.send(&query("{\"id\":1}")).await.unwrap();
    assert_eq!(
        (again.origin, again.body),
        (Origin::Cache, b"first".to_vec())
    );

    let seen = server.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].line, "POST /graphql HTTP/1.1");
    assert_eq!(seen[0].body, b"{\"id\":1}");
    assert_eq!(seen[0].header("content-type"), Some("application/json"));
    assert_eq!(seen[0].header("accept"), Some("application/json"));
    std::fs::remove_dir_all(folder).unwrap();
}

#[tokio::test]
async fn test_uncached_requests_always_go_out() {
    let server = Server::start(vec![reply(200, "a"), reply(200, "b")]);
    let folder = cache_folder("uncached");
    let client = HttpClient::new(options(), Some(ResponseCache::new(&folder))).unwrap();
    let request = HttpRequest::get(BOOKS, &server.url("/"))
        .unwrap()
        .uncached();
    assert_eq!(client.send(&request).await.unwrap().body, b"a");
    assert_eq!(client.send(&request).await.unwrap().body, b"b");
    assert!(!folder.exists());
}

#[tokio::test]
async fn test_oversized_answers_are_refused() {
    let server = Server::start(vec![reply(200, "0123456789")]);
    let client = HttpClient::new(
        HttpOptions {
            max_body: 4,
            ..options()
        },
        None,
    )
    .unwrap();
    let request = HttpRequest::get(BOOKS, &server.url("/cover.jpg")).unwrap();
    let (status, message) = http_error(client.send(&request).await);
    assert_eq!(status, Some(200));
    assert_eq!(message, "answer larger than 4 bytes");
    assert_eq!(server.seen().len(), 1, "not retried");
}

#[tokio::test]
async fn test_unreachable_providers_fail_after_the_retries() {
    // The connection closes without an answer (a port closed on purpose could
    // be taken meanwhile by another test's server).
    let server = Server::start(vec![reply(HANG_UP, ""), reply(HANG_UP, "")]);
    let client = HttpClient::new(
        HttpOptions {
            retries: 1,
            ..options()
        },
        None,
    )
    .unwrap();
    let request = HttpRequest::get(BOOKS, &server.url("/?api_key=secret")).unwrap();
    let (status, message) = http_error(client.send(&request).await);
    assert_eq!(status, None);
    assert!(message.ends_with("(2 attempts)"), "{message}");
    assert_eq!(server.seen().len(), 2);
    assert!(
        !message.contains("secret"),
        "the address is left out: {message}"
    );
}

#[tokio::test]
async fn test_slow_providers_time_out() {
    let mut slow = reply(200, "late");
    slow.delay = Duration::from_millis(500);
    let server = Server::start(vec![slow]);
    let client = HttpClient::new(
        HttpOptions {
            timeout: Duration::from_millis(100),
            retries: 0,
            ..options()
        },
        None,
    )
    .unwrap();
    let request = HttpRequest::get(BOOKS, &server.url("/")).unwrap();
    let (status, message) = http_error(client.send(&request).await);
    assert_eq!(status, None);
    assert!(message.contains("timed out"), "{message}");
}

#[tokio::test]
async fn test_invalid_headers_fail_without_retrying() {
    let client = HttpClient::new(options(), None).unwrap();
    let request = HttpRequest::get(BOOKS, "http://127.0.0.1:9/")
        .unwrap()
        .header("bad header", "x");
    let (status, _) = http_error(client.send(&request).await);
    assert_eq!(status, None);
}

#[tokio::test]
async fn test_requests_to_one_provider_are_spaced() {
    let server = Server::start(vec![reply(200, "1"), reply(200, "2")]);
    let client = HttpClient::new(options(), None).unwrap();
    let spaced = Service {
        name: "spaced",
        interval: Duration::from_millis(100),
    };
    let request = HttpRequest::get(spaced, &server.url("/"))
        .unwrap()
        .uncached();
    let start = Instant::now();
    client.send(&request).await.unwrap();
    client.clone().send(&request).await.unwrap();
    assert!(start.elapsed() >= Duration::from_millis(100));
}

#[test]
fn test_backoff_doubles_up_to_the_maximum() {
    let options = HttpOptions {
        backoff: Duration::from_secs(1),
        max_backoff: Duration::from_secs(10),
        ..HttpOptions::default()
    };
    let waits: Vec<u64> = (0..6)
        .map(|attempt| backoff(&options, attempt).as_secs())
        .collect();
    assert_eq!(waits, [1, 2, 4, 8, 10, 10]);
    let huge = HttpOptions {
        backoff: Duration::MAX,
        ..options
    };
    assert_eq!(backoff(&huge, 40), Duration::from_secs(10));
}

#[test]
fn test_prune_cache_keeps_fresh_answers_and_skips_offline() {
    let folder = cache_folder("prune");
    let cache = ResponseCache::new(&folder);
    cache.put("books", 1, 200, b"fresh").unwrap();
    let corrupt = || std::fs::write(folder.join("books").join("not-an-entry"), b"?").unwrap();
    corrupt();

    let offline = HttpOptions {
        offline: true,
        ..options()
    };
    let client = HttpClient::new(offline, Some(cache.clone())).unwrap();
    assert_eq!(
        client.prune_cache().unwrap(),
        0,
        "the cache is all there is offline"
    );
    let without_cache = HttpClient::new(options(), None).unwrap();
    assert_eq!(without_cache.prune_cache().unwrap(), 0);

    let client = HttpClient::new(options(), Some(cache.clone())).unwrap();
    assert_eq!(client.prune_cache().unwrap(), 1);
    assert!(cache.get("books", 1, 1024).is_some());
    std::fs::remove_dir_all(folder).unwrap();
}
