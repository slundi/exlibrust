//! HTTP access shared by the online metadata providers: one connection pool,
//! the `exlibrust/<version>` user agent, timeouts, retries with backoff on
//! rate limits (429) and server errors (5xx), per-provider rate limiting, and
//! an on-disk cache of the answers.
//!
//! Needs a tokio runtime, like `reqwest`.

mod cache;
mod limit;
mod request;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

pub use cache::{CachedResponse, ResponseCache};
use limit::RateLimiter;
use request::status_text;
pub use request::{HttpRequest, HttpResponse, Origin, Service};
use reqwest::{StatusCode, header::RETRY_AFTER};

use crate::{Error, Result};

/// Sent with every request, as the providers ask.
pub const USER_AGENT: &str = concat!(
    "exlibrust/",
    env!("CARGO_PKG_VERSION"),
    " (+",
    env!("CARGO_PKG_HOMEPAGE"),
    ")"
);

/// [`HttpClient::prune_cache`] deletes cached answers older than this many
/// cache lifetimes.
pub const PRUNE_AFTER_LIFETIMES: u32 = 4;

/// Network settings (`[online]` in the configuration).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HttpOptions {
    /// Longest time for a whole request, answer included.
    pub timeout: Duration,
    /// Longest time to connect.
    pub connect_timeout: Duration,
    /// Further attempts after a rate limit, a server error or a network
    /// failure.
    pub retries: u32,
    /// Wait before the first retry; doubled at each attempt.
    pub backoff: Duration,
    /// Longest wait before a retry. A provider asking (`Retry-After`) for
    /// longer is not retried.
    pub max_backoff: Duration,
    /// How long a cached answer is used without asking the provider again.
    pub cache_ttl: Duration,
    /// Answers from the cache only, however old.
    pub offline: bool,
    /// Largest answer accepted, in bytes.
    pub max_body: u64,
}

impl Default for HttpOptions {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(30),
            connect_timeout: Duration::from_secs(10),
            retries: 3,
            backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(60),
            cache_ttl: Duration::from_secs(30 * 86_400),
            offline: false,
            max_body: 16 * 1024 * 1024,
        }
    }
}

/// The HTTP client of every provider. Cloning is cheap and shares the
/// connections, the rate limits and the cache.
///
/// # Examples
///
/// ```no_run
/// use std::time::Duration;
///
/// use exlibrust_core::http::{HttpClient, HttpOptions, HttpRequest, ResponseCache, Service};
///
/// const OPEN_LIBRARY: Service = Service {
///     name: "openlibrary",
///     interval: Duration::from_secs(1),
/// };
///
/// # async fn lookup() -> exlibrust_core::Result<()> {
/// let cache = ResponseCache::new(exlibrust_core::Config::http_cache_path()?);
/// let client = HttpClient::new(HttpOptions::default(), Some(cache))?;
/// let request = HttpRequest::get(OPEN_LIBRARY, "https://openlibrary.org/isbn/9780140328721.json")?;
/// let response = client.send(&request).await?;
/// if response.status == 404 {
///     println!("unknown ISBN");
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct HttpClient {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    client: reqwest::Client,
    options: HttpOptions,
    cache: Option<Arc<ResponseCache>>,
    limiters: Mutex<HashMap<&'static str, Arc<RateLimiter>>>,
}

/// How one attempt ended.
enum Attempt {
    Done(HttpResponse),
    /// Worth another try, after `after` when the provider said so.
    Retry {
        status: Option<u16>,
        message: String,
        after: Option<Duration>,
    },
}

impl HttpClient {
    /// A client with `options`, caching in `cache` when given.
    ///
    /// # Errors
    ///
    /// [`Error::Http`] when the TLS setup fails.
    pub fn new(options: HttpOptions, cache: Option<ResponseCache>) -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(options.timeout)
            .connect_timeout(options.connect_timeout)
            .build()
            .map_err(|error| Error::Http {
                provider: "http",
                status: None,
                message: describe(error),
            })?;
        Ok(Self {
            inner: Arc::new(Inner {
                client,
                options,
                cache: cache.map(Arc::new),
                limiters: Mutex::new(HashMap::new()),
            }),
        })
    }

    /// The settings in use.
    #[must_use]
    pub fn options(&self) -> &HttpOptions {
        &self.inner.options
    }

    /// The cache, when there is one.
    #[must_use]
    pub fn cache(&self) -> Option<&ResponseCache> {
        self.inner.cache.as_deref()
    }

    /// Deletes the cached answers older than [`PRUNE_AFTER_LIFETIMES`]
    /// cache lifetimes ([`HttpOptions::cache_ttl`]), with
    /// [`ResponseCache::prune`]: answers past their lifetime are kept a
    /// while, they still serve when a provider is down. Nothing is deleted
    /// offline (the cache is all there is then) or without a cache. Returns
    /// how many files were deleted.
    ///
    /// Blocking file-system work: call it off the async threads.
    ///
    /// # Errors
    ///
    /// I/O errors listing the cache folders.
    pub fn prune_cache(&self) -> Result<usize> {
        let options = &self.inner.options;
        match self.cache() {
            Some(cache) if !options.offline => {
                cache.prune(options.cache_ttl.saturating_mul(PRUNE_AFTER_LIFETIMES))
            }
            _ => Ok(0),
        }
    }

    /// Answers `request`: from the cache while the answer is younger than
    /// [`HttpOptions::cache_ttl`], otherwise from the provider (successful
    /// answers are then cached). When the provider cannot be reached, or in
    /// offline mode, an older cached answer is used ([`Origin::Stale`]).
    ///
    /// # Errors
    ///
    /// - [`Error::Http`]: network failure, rate limit or server error after
    ///   the retries, or an answer over [`HttpOptions::max_body`];
    /// - [`Error::Offline`]: offline mode with nothing cached.
    pub async fn send(&self, request: &HttpRequest) -> Result<HttpResponse> {
        let options = &self.inner.options;
        let name = request.service.name;
        let key = request.cache_key();
        let cached = if request.cached {
            self.cached(name, key).await
        } else {
            None
        };
        let answer = |entry: CachedResponse, origin| HttpResponse {
            status: entry.status,
            body: entry.body,
            origin,
        };
        if let Some(entry) = cached.clone()
            && entry.age() < options.cache_ttl
        {
            log::debug!("{name}: answered from the cache");
            return Ok(answer(entry, Origin::Cache));
        }
        if options.offline {
            return cached
                .map(|entry| answer(entry, Origin::Stale))
                .ok_or(Error::Offline(name));
        }
        match self.fetch(request).await {
            Ok(response) => {
                if request.cached && response.is_success() {
                    self.store(name, key, &response).await;
                }
                Ok(response)
            }
            Err(error) => match cached {
                Some(entry) => {
                    log::warn!("{error}; using an older cached answer");
                    Ok(answer(entry, Origin::Stale))
                }
                None => Err(error),
            },
        }
    }

    /// Asks the provider, retrying rate limits, server errors and network
    /// failures.
    async fn fetch(&self, request: &HttpRequest) -> Result<HttpResponse> {
        let options = &self.inner.options;
        let name = request.service.name;
        let limiter = self.limiter(request.service);
        let mut attempt: u32 = 0;
        loop {
            limiter.wait().await;
            let (status, message, after) = match self.attempt(request).await? {
                Attempt::Done(response) => return Ok(response),
                Attempt::Retry {
                    status,
                    message,
                    after,
                } => (status, message, after),
            };
            let failed = |message: String| Error::Http {
                provider: name,
                status,
                message,
            };
            if attempt >= options.retries {
                let attempts = attempt + 1;
                let plural = if attempts == 1 { "" } else { "s" };
                return Err(failed(format!("{message} ({attempts} attempt{plural})")));
            }
            let delay = after.unwrap_or_else(|| backoff(options, attempt));
            if delay > options.max_backoff {
                return Err(failed(format!("{message}, retry in {} s", delay.as_secs())));
            }
            log::info!("{name}: {message}; retrying in {delay:?}");
            limiter.hold(Instant::now(), delay);
            attempt += 1;
        }
    }

    /// One request; `Err` when retrying cannot help.
    async fn attempt(&self, request: &HttpRequest) -> Result<Attempt> {
        let name = request.service.name;
        let mut builder = self
            .inner
            .client
            .request(request.method.clone(), request.url.clone());
        for (header, value) in &request.headers {
            builder = builder.header(header.as_str(), value.as_str());
        }
        if let Some(body) = &request.body {
            builder = builder.body(body.clone());
        }
        let mut response = match builder.send().await {
            Ok(response) => response,
            Err(error) if error.is_builder() || error.is_redirect() => {
                return Err(Error::Http {
                    provider: name,
                    status: None,
                    message: describe(error),
                });
            }
            Err(error) => {
                return Ok(Attempt::Retry {
                    status: None,
                    message: describe(error),
                    after: None,
                });
            }
        };
        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
            return Ok(Attempt::Retry {
                status: Some(status.as_u16()),
                message: format!("HTTP {}", status_text(status.as_u16())),
                after: retry_after(&response),
            });
        }
        let max_body = self.inner.options.max_body;
        let too_large = || Error::Http {
            provider: name,
            status: Some(status.as_u16()),
            message: format!("answer larger than {max_body} bytes"),
        };
        if response
            .content_length()
            .is_some_and(|length| length > max_body)
        {
            return Err(too_large());
        }
        let mut body = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    if (body.len() + chunk.len()) as u64 > max_body {
                        return Err(too_large());
                    }
                    body.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(error) => {
                    return Ok(Attempt::Retry {
                        status: Some(status.as_u16()),
                        message: describe(error),
                        after: None,
                    });
                }
            }
        }
        Ok(Attempt::Done(HttpResponse {
            status: status.as_u16(),
            body,
            origin: Origin::Network,
        }))
    }

    /// The limiter of `service`, created on its first request.
    fn limiter(&self, service: Service) -> Arc<RateLimiter> {
        let mut limiters = self
            .inner
            .limiters
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Arc::clone(
            limiters
                .entry(service.name)
                .or_insert_with(|| Arc::new(RateLimiter::new(service.interval))),
        )
    }

    /// Reads the cache off the async threads.
    async fn cached(&self, name: &'static str, key: u128) -> Option<CachedResponse> {
        let cache = Arc::clone(self.inner.cache.as_ref()?);
        let max_body = self.inner.options.max_body;
        tokio::task::spawn_blocking(move || cache.get(name, key, max_body))
            .await
            .unwrap_or_else(|error| {
                log::warn!("{name}: cache read failed: {error}");
                None
            })
    }

    /// Writes the cache off the async threads; a failure only costs a later
    /// request.
    async fn store(&self, name: &'static str, key: u128, response: &HttpResponse) {
        let Some(cache) = self.inner.cache.as_ref().map(Arc::clone) else {
            return;
        };
        let (status, body) = (response.status, response.body.clone());
        let stored = tokio::task::spawn_blocking(move || cache.put(name, key, status, &body)).await;
        match stored {
            Ok(Ok(())) => {}
            Ok(Err(error)) => log::warn!("{name}: cannot cache the answer: {error}"),
            Err(error) => log::warn!("{name}: cannot cache the answer: {error}"),
        }
    }
}

/// `backoff × 2^attempt`, at most `max_backoff`.
fn backoff(options: &HttpOptions, attempt: u32) -> Duration {
    options
        .backoff
        .checked_mul(1 << attempt.min(16))
        .map_or(options.max_backoff, |delay| delay.min(options.max_backoff))
}

/// `Retry-After` in seconds (the date form is left to the backoff).
fn retry_after(response: &reqwest::Response) -> Option<Duration> {
    let value = response.headers().get(RETRY_AFTER)?.to_str().ok()?;
    value.trim().parse().ok().map(Duration::from_secs)
}

/// The error and its causes, without the address (it may hold API keys).
fn describe(error: reqwest::Error) -> String {
    let error = error.without_url();
    let mut message = error.to_string();
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}

#[cfg(test)]
pub(crate) mod tests;
