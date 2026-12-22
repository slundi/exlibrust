//! [`lookup`]: the candidates of every provider for one book, ranked.

use tokio::task::JoinSet;

use super::{MatchTarget, Scored, auto_pick, combine, cover_source, rank};
use crate::{BookMetadata, Candidate, Error, Provider, SearchProvider};

/// What the providers answered for one book.
#[derive(Debug, Default)]
pub struct Lookup {
    /// Every candidate, best first (see [`rank`]).
    pub ranked: Vec<Scored>,
    /// Providers that failed (network, quota, key…), in provider order; the
    /// others' candidates are still ranked.
    pub failures: Vec<Error>,
}

/// A match certain enough to apply without asking ([`Lookup::certain`]).
#[derive(Debug, Clone, PartialEq)]
pub struct CertainMatch<'lookup> {
    /// The candidate chosen by [`auto_pick`].
    pub chosen: &'lookup Scored,
    /// What [`combine`] makes of it and the candidates that agree with it.
    pub metadata: BookMetadata,
    /// Where its cover comes from ([`cover_source`]), if any candidate has
    /// one.
    pub cover: Option<&'lookup Candidate>,
}

impl Lookup {
    /// What to apply without asking the user: the [`auto_pick`] of the
    /// candidates, if the match is certain, with its combined metadata and
    /// cover. `target` is the one the candidates were ranked against.
    #[must_use]
    pub fn certain(&self, target: &MatchTarget) -> Option<CertainMatch<'_>> {
        let chosen = auto_pick(target, &self.ranked)?;
        Some(CertainMatch {
            chosen,
            metadata: combine(target, &self.ranked, chosen),
            cover: cover_source(target, &self.ranked, chosen),
        })
    }
}

/// Asks every one of `providers` (in priority order, e.g. from
/// [`Provider::for_kind`]) for the target's
/// [`search_query`](MatchTarget::search_query), all at once, and ranks the
/// candidates. Nothing is asked when there is nothing to search.
///
/// Needs a tokio runtime, like the providers.
///
/// # Examples
///
/// ```no_run
/// use exlibrust_core::{ApiKeys, BookMetadata, HttpClient, HttpOptions, MediaKind, Provider};
/// use exlibrust_core::matching::{MatchTarget, auto_pick, lookup};
///
/// # async fn find() -> exlibrust_core::Result<()> {
/// let client = HttpClient::new(HttpOptions::default(), None)?;
/// let metadata = BookMetadata { title: Some("Berserk".into()), ..Default::default() };
/// let target = MatchTarget::new(metadata, MediaKind::Manga, Some("Berserk v01.cbz"));
/// let providers = Provider::for_kind(target.kind, &client, &ApiKeys::default());
/// let found = lookup(&target, &providers).await;
/// match auto_pick(&target, &found.ranked) {
///     Some(best) => println!("certain: {:?}", best.candidate.metadata.title),
///     None => println!("{} candidates to choose from", found.ranked.len()),
/// }
/// # Ok(())
/// # }
/// ```
pub async fn lookup(target: &MatchTarget, providers: &[Provider]) -> Lookup {
    let Some(query) = target.search_query() else {
        return Lookup::default();
    };
    let mut searches = JoinSet::new();
    for (priority, provider) in providers.iter().enumerate() {
        let provider = provider.clone();
        let query = query.clone();
        searches.spawn(async move { (priority, provider.search(&query).await) });
    }
    let mut answers = Vec::with_capacity(providers.len());
    while let Some(joined) = searches.join_next().await {
        match joined {
            Ok(answer) => answers.push(answer),
            Err(error) => log::error!("a provider search panicked: {error}"),
        }
    }
    answers.sort_by_key(|(priority, _)| *priority);
    let mut candidates = Vec::new();
    let mut failures = Vec::new();
    for (priority, answer) in answers {
        match answer {
            Ok(found) => candidates.extend(found),
            Err(error) => {
                log::warn!("{error}");
                failures.push(error);
            }
        }
        log::debug!("{} answered", providers[priority].name());
    }
    Lookup {
        ranked: rank(target, candidates),
        failures,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{
        BookMetadata, HttpClient, HttpOptions, MediaKind,
        http::tests::{Server, reply},
        matching::auto_pick,
        provider::{AniList, Jikan, MangaDex},
    };

    fn client() -> HttpClient {
        let options = HttpOptions {
            timeout: Duration::from_secs(5),
            retries: 0,
            ..HttpOptions::default()
        };
        HttpClient::new(options, None).unwrap()
    }

    fn berserk() -> MatchTarget {
        let metadata = BookMetadata {
            title: Some("Berserk T01".into()),
            authors: vec!["Kentaro Miura".into()],
            ..BookMetadata::default()
        };
        MatchTarget::new(metadata, MediaKind::Manga, None)
    }

    #[tokio::test]
    async fn test_lookup_ranks_every_provider_and_keeps_failures() {
        // One server per provider: the answers do not depend on the order
        // the requests arrive in.
        let anilist = Server::start(vec![reply(
            200,
            include_str!("../provider/fixtures/anilist.json"),
        )]);
        let mangadex = Server::start(vec![reply(503, "down")]);
        let jikan = Server::start(vec![reply(
            200,
            include_str!("../provider/fixtures/jikan.json"),
        )]);
        let client = client();
        let providers = [
            Provider::AniList(AniList::with_base(client.clone(), &anilist.url("/"))),
            Provider::MangaDex(MangaDex::with_base(client.clone(), &mangadex.url(""))),
            Provider::Jikan(Jikan::with_base(client, &jikan.url(""))),
        ];
        let target = berserk();
        let found = lookup(&target, &providers).await;

        assert_eq!(found.failures.len(), 1);
        assert!(found.failures[0].to_string().starts_with("mangadex: "));
        assert_eq!(found.ranked.len(), 4);
        // Berserk from AniList and from Jikan score the same: AniList, asked
        // first, stays first.
        let best = &found.ranked[0];
        assert_eq!(best.candidate.provider, "anilist");
        assert_eq!(best.priority, 0);
        assert_eq!(found.ranked[1].candidate.provider, "jikan");
        assert_eq!(
            auto_pick(&target, &found.ranked).map(|scored| scored.candidate.provider),
            Some("anilist")
        );
        // Both searched "Berserk", without the volume.
        assert!(jikan.seen()[0].line.contains("q=Berserk&"));

        let certain = found.certain(&target).unwrap();
        assert_eq!(certain.chosen.candidate.provider, "anilist");
        assert_eq!(certain.cover.map(|cover| cover.provider), Some("anilist"));
        let metadata = certain.metadata;
        assert_eq!(metadata.series.as_deref(), Some("Berserk"));
        // A series brings no title: the target's is kept by the merge.
        assert_eq!(metadata.title, None);
    }

    #[test]
    fn test_certain_without_a_certain_match_is_none() {
        assert!(Lookup::default().certain(&berserk()).is_none());
        let candidate = crate::Candidate {
            provider: "jikan",
            provider_id: "1".into(),
            metadata: BookMetadata {
                title: Some("Vagabond".into()),
                ..BookMetadata::default()
            },
            cover_url: None,
        };
        let target = berserk();
        let found = Lookup {
            ranked: rank(&target, [candidate]),
            failures: Vec::new(),
        };
        assert!(found.certain(&target).is_none());
    }

    #[tokio::test]
    async fn test_lookup_without_anything_to_search_asks_nobody() {
        let server = Server::start(Vec::new());
        let providers = [Provider::Jikan(Jikan::with_base(client(), &server.url("")))];
        let target = MatchTarget::new(BookMetadata::default(), MediaKind::Manga, None);
        let found = lookup(&target, &providers).await;
        assert!(found.ranked.is_empty());
        assert!(found.failures.is_empty());
        assert!(server.seen().is_empty());
        assert!(lookup(&berserk(), &[]).await.ranked.is_empty());
    }
}
