//! What the providers ask ([`HttpRequest`]) and what they get back
//! ([`HttpResponse`]).

use std::{fmt, time::Duration};

use reqwest::{Method, Url};

use crate::{Error, Result};

/// The provider a request is for: names its rate limit, its cache folder and
/// its errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Service {
    /// Provider name (e.g. `"openlibrary"`).
    pub name: &'static str,
    /// Least time between the starts of two requests to the provider. The
    /// first request seen for a name sets it for the life of the client.
    pub interval: Duration,
}

/// An HTTP request to a provider.
///
/// Its `Debug` output leaves out the query string and the header values,
/// which may hold API keys.
///
/// # Examples
///
/// ```
/// use std::time::Duration;
///
/// use exlibrust_core::http::{HttpRequest, Service};
///
/// const OPEN_LIBRARY: Service = Service {
///     name: "openlibrary",
///     interval: Duration::from_secs(1),
/// };
/// let request = HttpRequest::get(OPEN_LIBRARY, "https://openlibrary.org/search.json")?
///     .query("title", "Les Misérables")
///     .query("limit", "5");
/// assert_eq!(
///     request.url(),
///     "https://openlibrary.org/search.json?title=Les+Mis%C3%A9rables&limit=5"
/// );
/// assert!(HttpRequest::get(OPEN_LIBRARY, "file:///etc/passwd").is_err());
/// # Ok::<(), exlibrust_core::Error>(())
/// ```
#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub(super) service: Service,
    pub(super) method: Method,
    pub(super) url: Url,
    pub(super) headers: Vec<(String, String)>,
    pub(super) body: Option<Vec<u8>>,
    pub(super) cached: bool,
}

impl HttpRequest {
    /// A GET request.
    ///
    /// # Errors
    ///
    /// [`Error::Http`] when `url` is not an `http` or `https` address.
    pub fn get(service: Service, url: &str) -> Result<Self> {
        Self::new(service, Method::GET, url)
    }

    /// A POST request with a body of type `content_type` (e.g. a GraphQL
    /// query as `application/json`).
    ///
    /// # Errors
    ///
    /// [`Error::Http`] when `url` is not an `http` or `https` address.
    pub fn post(
        service: Service,
        url: &str,
        content_type: &str,
        body: impl Into<Vec<u8>>,
    ) -> Result<Self> {
        let mut request =
            Self::new(service, Method::POST, url)?.header("content-type", content_type);
        request.body = Some(body.into());
        Ok(request)
    }

    fn new(service: Service, method: Method, url: &str) -> Result<Self> {
        let invalid = |message: String| Error::Http {
            provider: service.name,
            status: None,
            message,
        };
        let url = Url::parse(url).map_err(|error| invalid(format!("invalid address: {error}")))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(invalid(format!(
                "only http and https addresses are fetched, not {}:",
                url.scheme()
            )));
        }
        Ok(Self {
            service,
            method,
            url,
            headers: Vec::new(),
            body: None,
            cached: true,
        })
    }

    /// Appends `name=value` to the query string, percent-encoded.
    #[must_use]
    pub fn query(mut self, name: &str, value: &str) -> Self {
        self.url.query_pairs_mut().append_pair(name, value);
        self
    }

    /// Adds a header. An invalid name or value fails when the request is sent.
    #[must_use]
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    /// Neither answered from nor stored in the cache.
    #[must_use]
    pub const fn uncached(mut self) -> Self {
        self.cached = false;
        self
    }

    /// The provider the request is for.
    #[must_use]
    pub const fn service(&self) -> Service {
        self.service
    }

    /// The full address, query string included.
    #[must_use]
    pub fn url(&self) -> &str {
        self.url.as_str()
    }

    /// Identifies the request in the cache: a hash of the method, the
    /// address, the headers and the body.
    pub(super) fn cache_key(&self) -> u128 {
        let mut hasher = twox_hash::XxHash3_128::new();
        let mut field = |bytes: &[u8]| {
            hasher.write(&(bytes.len() as u64).to_le_bytes());
            hasher.write(bytes);
        };
        field(self.method.as_str().as_bytes());
        field(self.url.as_str().as_bytes());
        for (name, value) in &self.headers {
            field(name.to_ascii_lowercase().as_bytes());
            field(value.as_bytes());
        }
        if let Some(body) = &self.body {
            field(body);
        }
        hasher.finish_128()
    }
}

impl fmt::Debug for HttpRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut address = self.url.clone();
        let hidden = address.query().is_some();
        address.set_query(None);
        let address = if hidden {
            format!("{address}?…")
        } else {
            address.to_string()
        };
        formatter
            .debug_struct("HttpRequest")
            .field("service", &self.service.name)
            .field("method", &self.method.as_str())
            .field("url", &address)
            .field(
                "headers",
                &self
                    .headers
                    .iter()
                    .map(|(name, _)| name)
                    .collect::<Vec<_>>(),
            )
            .field("body", &self.body.as_ref().map(Vec::len))
            .field("cached", &self.cached)
            .finish()
    }
}

/// Where an answer came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Fetched from the provider now.
    Network,
    /// From the cache, younger than the cache lifetime.
    Cache,
    /// From the cache, older than its lifetime: offline mode, or the provider
    /// could not be reached.
    Stale,
}

/// A provider's answer. Every status but a rate limit or a server error is
/// returned as is: a 404 is a valid "not found".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// HTTP status.
    pub status: u16,
    /// Body, at most [`HttpOptions::max_body`](super::HttpOptions::max_body)
    /// bytes.
    pub body: Vec<u8>,
    /// Where it came from.
    pub origin: Origin,
}

impl HttpResponse {
    /// Whether the status is 2xx.
    #[must_use]
    pub const fn is_success(&self) -> bool {
        self.status >= 200 && self.status < 300
    }

    /// The response when its status is 2xx.
    ///
    /// # Errors
    ///
    /// [`Error::Http`] naming `provider` and the status otherwise.
    pub fn require_success(self, provider: &'static str) -> Result<Self> {
        if self.is_success() {
            return Ok(self);
        }
        Err(Error::Http {
            provider,
            status: Some(self.status),
            message: format!("HTTP {}", status_text(self.status)),
        })
    }
}

/// `404 Not Found`, or the bare code when it is unknown.
pub(super) fn status_text(status: u16) -> String {
    match reqwest::StatusCode::from_u16(status)
        .ok()
        .and_then(|code| code.canonical_reason())
    {
        Some(reason) => format!("{status} {reason}"),
        None => status.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JIKAN: Service = Service {
        name: "jikan",
        interval: Duration::ZERO,
    };

    #[test]
    fn test_only_web_addresses_are_accepted() {
        for address in ["file:///etc/passwd", "ftp://example.org/", "not an address"] {
            match HttpRequest::get(JIKAN, address) {
                Err(Error::Http {
                    provider: "jikan",
                    status: None,
                    ..
                }) => {}
                other => panic!("{address}: {other:?}"),
            }
        }
        let request = HttpRequest::get(JIKAN, "http://localhost:8080/manga").unwrap();
        assert_eq!(request.service(), JIKAN);
        assert_eq!(request.url(), "http://localhost:8080/manga");
    }

    #[test]
    fn test_cache_key_covers_method_address_headers_and_body() {
        let get = HttpRequest::get(JIKAN, "https://api.jikan.moe/v4/manga").unwrap();
        let keys = [
            get.cache_key(),
            get.clone().query("q", "berserk").cache_key(),
            get.clone().header("Accept", "application/json").cache_key(),
            HttpRequest::post(JIKAN, get.url(), "application/json", "{}")
                .unwrap()
                .cache_key(),
            HttpRequest::post(JIKAN, get.url(), "application/json", "[]")
                .unwrap()
                .cache_key(),
        ];
        for (index, key) in keys.iter().enumerate() {
            assert!(!keys[..index].contains(key), "key {index} repeats");
        }
        // Header names are case-insensitive.
        assert_eq!(
            get.clone().header("ACCEPT", "a").cache_key(),
            get.clone().header("accept", "a").cache_key()
        );
        // Field boundaries are part of the key.
        assert_ne!(
            get.clone().header("ab", "c").cache_key(),
            get.clone().header("a", "bc").cache_key()
        );
        assert_eq!(get.clone().uncached().cache_key(), get.cache_key());
    }

    #[test]
    fn test_debug_hides_the_query_and_header_values() {
        let request = HttpRequest::get(JIKAN, "https://comicvine.example/api/")
            .unwrap()
            .query("api_key", "secret")
            .header("Authorization", "Bearer hidden");
        let debug = format!("{request:?}");
        assert!(!debug.contains("secret"), "{debug}");
        assert!(!debug.contains("hidden"), "{debug}");
        assert!(
            debug.contains("https://comicvine.example/api/?…"),
            "{debug}"
        );
        assert!(debug.contains("Authorization"), "{debug}");
        let plain = format!(
            "{:?}",
            HttpRequest::get(JIKAN, "https://a.example/").unwrap()
        );
        assert!(plain.contains("\"https://a.example/\""), "{plain}");
    }

    #[test]
    fn test_require_success_turns_statuses_into_errors() {
        let response = |status| HttpResponse {
            status,
            body: Vec::new(),
            origin: Origin::Network,
        };
        assert!(response(204).require_success("jikan").is_ok());
        match response(404).require_success("jikan") {
            Err(Error::Http {
                provider: "jikan",
                status: Some(404),
                message,
            }) => assert_eq!(message, "HTTP 404 Not Found"),
            other => panic!("{other:?}"),
        }
        assert!(!response(199).is_success());
        assert!(!response(300).is_success());
        assert_eq!(status_text(599), "599");
    }
}
