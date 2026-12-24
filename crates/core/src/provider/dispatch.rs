//! [`Provider`]: the built-in providers behind one type (enum dispatch), and
//! their choice by [`MediaKind`].

use super::{
    AniList, ApiKeys, Candidate, ComicVine, CommentProvider, CoverProvider, GoogleBooks, Jikan,
    MangaDex, OpenLibrary, SearchProvider, SearchQuery,
};
use crate::{Cover, HttpClient, MediaKind, Result};

/// One of the built-in providers.
///
/// # Examples
///
/// ```no_run
/// use exlibrust_core::{
///     ApiKeys, BookMetadata, HttpClient, HttpOptions, MediaKind, Provider, SearchProvider,
///     SearchQuery,
/// };
///
/// # async fn lookup() -> exlibrust_core::Result<()> {
/// let client = HttpClient::new(HttpOptions::default(), None)?;
/// let metadata = BookMetadata { title: Some("Berserk".into()), ..Default::default() };
/// let query = SearchQuery::from_metadata(&metadata).expect("a title");
/// for provider in Provider::for_kind(MediaKind::Manga, &client, &ApiKeys::default()) {
///     let candidates = provider.search(&query).await?;
///     println!("{}: {} candidates", provider.name(), candidates.len());
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub enum Provider {
    /// OpenLibrary: books, any kind by ISBN.
    OpenLibrary(OpenLibrary),
    /// Google Books: books, any kind by ISBN.
    GoogleBooks(GoogleBooks),
    /// Comic Vine: western comics (needs a key).
    ComicVine(ComicVine),
    /// AniList: manga.
    AniList(AniList),
    /// MangaDex: manga.
    MangaDex(MangaDex),
    /// Jikan (MyAnimeList): manga.
    Jikan(Jikan),
}

/// Runs `$call` on the provider inside `$self`, named `$provider`.
macro_rules! dispatch {
    ($self:expr, $provider:ident => $call:expr) => {
        match $self {
            Provider::OpenLibrary($provider) => $call,
            Provider::GoogleBooks($provider) => $call,
            Provider::ComicVine($provider) => $call,
            Provider::AniList($provider) => $call,
            Provider::MangaDex($provider) => $call,
            Provider::Jikan($provider) => $call,
        }
    };
}

impl Provider {
    /// Every provider that can be used with `keys` (Comic Vine needs one).
    #[must_use]
    pub fn all(client: &HttpClient, keys: &ApiKeys) -> Vec<Self> {
        let mut providers = vec![
            Self::OpenLibrary(OpenLibrary::new(client.clone())),
            Self::GoogleBooks(GoogleBooks::new(client.clone(), keys.google_books.clone())),
        ];
        if let Some(key) = &keys.comic_vine {
            providers.push(Self::ComicVine(ComicVine::new(client.clone(), key.clone())));
        }
        providers.extend([
            Self::AniList(AniList::new(client.clone())),
            Self::MangaDex(MangaDex::new(client.clone())),
            Self::Jikan(Jikan::new(client.clone())),
        ]);
        providers
    }

    /// The providers worth asking about a `kind` of book, highest priority
    /// first: the specialists of comics or manga, then the book databases
    /// (which know the ISBNs of every kind).
    #[must_use]
    pub fn for_kind(kind: MediaKind, client: &HttpClient, keys: &ApiKeys) -> Vec<Self> {
        let (mut specialists, books): (Vec<_>, Vec<_>) = Self::all(client, keys)
            .into_iter()
            .filter(|provider| provider.supports(kind))
            .partition(|provider| !matches!(provider, Self::OpenLibrary(_) | Self::GoogleBooks(_)));
        specialists.extend(books);
        specialists
    }

    /// Names of the providers suited to `kind` that are left out because
    /// `keys` lacks theirs (Comic Vine for comics without a key).
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::{ApiKeys, HttpClient, HttpOptions, MediaKind, Provider};
    ///
    /// let client = HttpClient::new(HttpOptions::default(), None)?;
    /// let keys = ApiKeys::default();
    /// assert_eq!(Provider::missing_key(MediaKind::Comic, &client, &keys), ["comicvine"]);
    /// assert!(Provider::missing_key(MediaKind::Book, &client, &keys).is_empty());
    /// # Ok::<(), exlibrust_core::Error>(())
    /// ```
    #[must_use]
    pub fn missing_key(kind: MediaKind, client: &HttpClient, keys: &ApiKeys) -> Vec<&'static str> {
        let comic_vine = ComicVine::new(client.clone(), String::new());
        if keys.comic_vine.is_none() && comic_vine.supports(kind) {
            vec![ComicVine::NAME]
        } else {
            Vec::new()
        }
    }

    /// Downloads the cover of `candidate` from the provider that found it
    /// ([`Candidate::provider`]). `Ok(None)` when the candidate has no
    /// cover, or its provider cannot be used with `keys`.
    ///
    /// # Errors
    ///
    /// As [`CoverProvider::cover`]: network, quota or offline errors, an
    /// answer that is not an image.
    pub async fn cover_of(
        candidate: &Candidate,
        client: &HttpClient,
        keys: &ApiKeys,
    ) -> Result<Option<Cover>> {
        let provider = Self::all(client, keys)
            .into_iter()
            .find(|provider| provider.name() == candidate.provider);
        match provider {
            Some(provider) => provider.cover(candidate).await,
            None => {
                log::warn!("no provider {} for the cover", candidate.provider);
                Ok(None)
            }
        }
    }
}

impl SearchProvider for Provider {
    fn name(&self) -> &'static str {
        dispatch!(self, provider => provider.name())
    }

    fn supports(&self, kind: MediaKind) -> bool {
        dispatch!(self, provider => provider.supports(kind))
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<Candidate>> {
        dispatch!(self, provider => provider.search(query).await)
    }
}

impl CommentProvider for Provider {
    async fn comment(&self, candidate: &Candidate) -> Result<Option<String>> {
        dispatch!(self, provider => provider.comment(candidate).await)
    }
}

impl CoverProvider for Provider {
    async fn cover(&self, candidate: &Candidate) -> Result<Option<Cover>> {
        dispatch!(self, provider => provider.cover(candidate).await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HttpOptions;

    fn names(providers: &[Provider]) -> Vec<&'static str> {
        providers.iter().map(SearchProvider::name).collect()
    }

    fn client() -> HttpClient {
        HttpClient::new(HttpOptions::default(), None).unwrap()
    }

    #[test]
    fn test_all_needs_a_key_for_comic_vine() {
        let without = Provider::all(&client(), &ApiKeys::default());
        assert_eq!(
            names(&without),
            ["openlibrary", "googlebooks", "anilist", "mangadex", "jikan"]
        );
        let keys = ApiKeys {
            comic_vine: Some("key".into()),
            ..ApiKeys::default()
        };
        assert!(names(&Provider::all(&client(), &keys)).contains(&"comicvine"));
    }

    #[test]
    fn test_missing_key_names_comic_vine_for_comics_only() {
        let client = client();
        let without = ApiKeys::default();
        assert_eq!(
            Provider::missing_key(MediaKind::Comic, &client, &without),
            ["comicvine"]
        );
        assert!(Provider::missing_key(MediaKind::Manga, &client, &without).is_empty());
        let keys = ApiKeys {
            comic_vine: Some("key".into()),
            ..ApiKeys::default()
        };
        assert!(Provider::missing_key(MediaKind::Comic, &client, &keys).is_empty());
    }

    #[test]
    fn test_for_kind_puts_specialists_first() {
        let keys = ApiKeys {
            comic_vine: Some("key".into()),
            ..ApiKeys::default()
        };
        let client = client();
        assert_eq!(
            names(&Provider::for_kind(MediaKind::Book, &client, &keys)),
            ["openlibrary", "googlebooks"]
        );
        assert_eq!(
            names(&Provider::for_kind(MediaKind::Comic, &client, &keys)),
            ["comicvine", "openlibrary", "googlebooks"]
        );
        assert_eq!(
            names(&Provider::for_kind(MediaKind::Manga, &client, &keys)),
            ["anilist", "mangadex", "jikan", "openlibrary", "googlebooks"]
        );
        assert_eq!(
            names(&Provider::for_kind(
                MediaKind::Comic,
                &client,
                &ApiKeys::default()
            )),
            ["openlibrary", "googlebooks"]
        );
    }

    #[tokio::test]
    async fn test_cover_of_asks_the_candidate_provider() {
        let mut png = Vec::new();
        image::DynamicImage::new_rgb8(2, 3)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let mut answer = crate::http::tests::reply(200, "");
        answer.body = png;
        let server = crate::http::tests::Server::start(vec![answer]);
        let candidate = |provider, cover_url: Option<String>| Candidate {
            provider,
            provider_id: "1".into(),
            metadata: crate::BookMetadata::default(),
            cover_url,
        };
        let client = client();
        let keys = ApiKeys::default();
        let url = Some(server.url("/cover.png"));

        let cover = Provider::cover_of(&candidate("openlibrary", url.clone()), &client, &keys)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(cover.media_type, "image/png");
        assert_eq!(server.seen().len(), 1);
        // No cover, a provider unknown or without its key: nothing asked.
        for (provider, url) in [
            ("openlibrary", None),
            ("elsewhere", url.clone()),
            ("comicvine", url),
        ] {
            let found = Provider::cover_of(&candidate(provider, url), &client, &keys).await;
            assert!(found.unwrap().is_none(), "{provider}");
        }
        assert_eq!(server.seen().len(), 1);
    }

    #[test]
    fn test_every_provider_supports_what_for_kind_says() {
        for provider in Provider::all(
            &client(),
            &ApiKeys {
                comic_vine: Some("key".into()),
                ..ApiKeys::default()
            },
        ) {
            let kinds = [MediaKind::Book, MediaKind::Comic, MediaKind::Manga];
            assert!(
                kinds.iter().any(|kind| provider.supports(*kind)),
                "{}",
                provider.name()
            );
        }
    }
}
