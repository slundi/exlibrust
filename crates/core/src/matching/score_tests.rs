//! Scores, ranking, automatic choice and candidate agreement.

use super::{
    score::{agree, candidate_volume},
    *,
};
use crate::{Candidate, Isbn};

fn local(title: &str, authors: &[&str]) -> BookMetadata {
    BookMetadata {
        title: Some(title.into()),
        authors: authors.iter().map(|author| (*author).to_owned()).collect(),
        ..BookMetadata::default()
    }
}

fn candidate(provider: &'static str, title: &str, authors: &[&str]) -> Candidate {
    Candidate {
        provider,
        provider_id: title.into(),
        metadata: local(title, authors),
        cover_url: None,
    }
}

/// A series candidate, as AniList gives them.
fn series(title: &str, authors: &[&str]) -> Candidate {
    let mut candidate = candidate("anilist", title, authors);
    candidate.metadata.series = Some(title.into());
    candidate.metadata.year = Some(1989);
    candidate
}

fn book(title: &str, authors: &[&str]) -> MatchTarget {
    MatchTarget::new(local(title, authors), MediaKind::Book, None)
}

fn manga(title: &str, authors: &[&str], file: &str) -> MatchTarget {
    MatchTarget::new(local(title, authors), MediaKind::Manga, Some(file))
}

const HERBERT: &[&str] = &["Frank Herbert"];

#[test]
fn test_same_isbn_is_a_certain_match() {
    let isbn = Isbn::parse("9780441172719").unwrap();
    let mut metadata = local("Dune", &[]);
    metadata.isbn = Some(isbn.clone());
    let target = MatchTarget::new(metadata, MediaKind::Book, None);
    let mut remote = candidate("openlibrary", "Something else", HERBERT);
    remote.metadata.isbn = Some(isbn);
    let score = score(&target, &remote);
    assert_eq!(score.total, 1.0);
    assert_eq!(score.isbn, Some(true));
    assert!(score.is_certain());

    remote.metadata.isbn = Some(Isbn::parse("9780340839935").unwrap());
    let score = super::score(&target, &remote);
    assert_eq!(score.isbn, Some(false));
    assert!(score.total < 0.5, "{score:?}");
    assert!(!score.is_certain());
}

#[test]
fn test_title_forms_ignore_subtitles_articles_and_case() {
    let target = book("The Hobbit", &["Tolkien, J.R.R."]);
    let remote = candidate(
        "googlebooks",
        "Hobbit: or There and Back Again",
        &["J. R. R. Tolkien"],
    );
    let score = score(&target, &remote);
    assert_eq!(score.title, 1.0);
    assert_eq!(score.authors, Some(1.0));
    assert_eq!(score.total, 1.0);
    assert!(score.is_certain());
}

#[test]
fn test_weights_follow_the_known_fields() {
    // Title only.
    let score = super::score(
        &book("Dune", &[]),
        &candidate("openlibrary", "Dune", HERBERT),
    );
    assert_eq!(score.authors, None);
    assert_eq!(score.total, 1.0);
    assert!(!score.is_certain(), "no author to confirm");

    // Title, wrong author, year a year apart.
    let mut target = book("Dune", &["Brian Herbert"]);
    target.metadata.year = Some(1965);
    let mut remote = candidate("openlibrary", "Dune", HERBERT);
    remote.metadata.year = Some(1966);
    let score = super::score(&target, &remote);
    assert_eq!(score.authors, Some(0.5));
    assert_eq!(score.year, Some(0.5));
    assert!((score.total - (0.6 + 0.3 * 0.5 + 0.1 * 0.5)).abs() < 1e-6);

    remote.metadata.year = Some(2020);
    assert_eq!(super::score(&target, &remote).year, Some(0.0));
}

#[test]
fn test_a_missing_title_scores_zero_on_title() {
    let target = MatchTarget::new(BookMetadata::default(), MediaKind::Book, None);
    let score = score(&target, &candidate("openlibrary", "Dune", HERBERT));
    assert_eq!(score.title, 0.0);
    assert_eq!(score.total, 0.0);
}

#[test]
fn test_other_volumes_score_half() {
    let target = manga("Berserk T01", &["Kentaro Miura"], "Berserk T01.cbz");
    let first = candidate("googlebooks", "Berserk, Vol. 1", &["Kentarou Miura"]);
    let second = candidate("googlebooks", "Berserk, Vol. 2", &["Kentarou Miura"]);
    let right = score(&target, &first);
    assert_eq!(right.volume, Some(true));
    assert_eq!(right.total, 1.0);
    assert!(right.is_certain());
    let wrong = score(&target, &second);
    assert_eq!(wrong.volume, Some(false));
    assert_eq!(wrong.total, 0.5);
    assert!(!wrong.is_certain());
}

#[test]
fn test_series_candidates_match_the_series_without_year_or_volume() {
    let mut metadata = local("The Black Swordsman", &["Kentaro Miura"]);
    metadata.series = Some("Berserk".into());
    metadata.year = Some(2003);
    let target = MatchTarget::new(metadata, MediaKind::Manga, Some("Berserk v01.cbz"));
    let score = score(
        &target,
        &series("Berserk", &["Kentarou Miura", "Studio Gaga"]),
    );
    assert_eq!(score.title, 1.0);
    assert_eq!(score.year, None);
    assert_eq!(score.volume, None);
    assert!(score.is_certain());

    // A book is not matched by its series name.
    let mut messiah = local("Dune Messiah", HERBERT);
    messiah.series = Some("Dune".into());
    let target = MatchTarget::new(messiah, MediaKind::Book, None);
    assert!(super::score(&target, &candidate("openlibrary", "Dune", HERBERT)).title < 0.7);
}

#[test]
fn test_untitled_books_compare_their_series() {
    let metadata = BookMetadata {
        series: Some("Berserk".into()),
        ..BookMetadata::default()
    };
    let target = MatchTarget::new(metadata, MediaKind::Manga, Some("v02.cbz"));
    let remote = candidate("googlebooks", "Berserk, Vol. 2", &[]);
    assert_eq!(score(&target, &remote).title, 1.0);
}

#[test]
fn test_rank_sorts_best_first_and_keeps_ties_in_order() {
    let target = book("Dune", HERBERT);
    let ranked = rank(
        &target,
        [
            candidate("openlibrary", "Dune Messiah", HERBERT),
            candidate("openlibrary", "Dune", HERBERT),
            candidate("googlebooks", "Dune", HERBERT),
        ],
    );
    let order: Vec<(&str, usize)> = ranked
        .iter()
        .map(|scored| (scored.candidate.provider, scored.priority))
        .collect();
    assert_eq!(
        order,
        [("openlibrary", 1), ("googlebooks", 2), ("openlibrary", 0)]
    );
    assert!(rank(&target, []).is_empty());
}

#[test]
fn test_auto_pick_takes_a_certain_unrivalled_match() {
    let target = book("Dune", HERBERT);
    // The same book from two providers is no rival.
    let ranked = rank(
        &target,
        [
            candidate("openlibrary", "Dune", HERBERT),
            candidate("googlebooks", "Dune: Deluxe Edition", &["Herbert, Frank"]),
            candidate("openlibrary", "Dune Messiah", HERBERT),
        ],
    );
    let picked = auto_pick(&target, &ranked).unwrap();
    assert_eq!(picked.priority, 0);
    assert!(auto_pick(&target, &[]).is_none());
}

#[test]
fn test_auto_pick_asks_when_unsure() {
    // No author on the local side: never certain.
    let anonymous = book("Dune", &[]);
    let ranked = rank(&anonymous, [candidate("openlibrary", "Dune", HERBERT)]);
    assert!(auto_pick(&anonymous, &ranked).is_none());

    // Below the threshold.
    let target = book("Dune", HERBERT);
    let ranked = rank(&target, [candidate("openlibrary", "Dune Messiah", HERBERT)]);
    assert!(ranked[0].score.total < AUTO_APPLY);
    assert!(auto_pick(&target, &ranked).is_none());

    // Two different books, both close: the same title by either author.
    let both = book("Dune", &["Frank Herbert", "Brian Herbert"]);
    let ranked = rank(
        &both,
        [
            candidate("openlibrary", "Dune", HERBERT),
            candidate("googlebooks", "Dune", &["Brian Herbert"]),
        ],
    );
    assert_eq!(ranked[1].score.total, ranked[0].score.total);
    assert!(auto_pick(&both, &ranked).is_none());

    // Editions of the same book (other ISBNs) are no rivals.
    let mut first = candidate("googlebooks", "Dune", HERBERT);
    first.metadata.isbn = Some(Isbn::parse("9780441172719").unwrap());
    let mut second = candidate("googlebooks", "Dune", HERBERT);
    second.metadata.isbn = Some(Isbn::parse("9780340839935").unwrap());
    let ranked = rank(&target, [first, second]);
    assert_eq!(auto_pick(&target, &ranked).unwrap().priority, 0);
}

#[test]
fn test_agree_compares_isbn_title_authors_and_volume() {
    let target = manga("Berserk", &[], "Berserk v03.cbz");
    let mut first = candidate("googlebooks", "Berserk, Vol. 3", &["Kentaro Miura"]);
    let mut same = candidate("openlibrary", "Berserk Volume 3", &["Miura, Kentarou"]);
    assert!(agree(&target, &first, &same));
    assert!(agree(&target, &first, &series("Berserk", &[])));
    assert!(!agree(
        &target,
        &first,
        &candidate("openlibrary", "Berserk Volume 4", &[])
    ));
    assert!(!agree(
        &target,
        &first,
        &candidate("openlibrary", "Berserk, Vol. 3", &["Someone Else"])
    ));
    assert!(!agree(
        &target,
        &first,
        &candidate("openlibrary", "Claymore", &[])
    ));

    // The same ISBN whatever the titles; another ISBN is another edition.
    first.metadata.isbn = Some(Isbn::parse("9781593070205").unwrap());
    let mut renamed = candidate("openlibrary", "Kenpuu Denki 3", &[]);
    renamed.metadata.isbn = first.metadata.isbn.clone();
    assert!(agree(&target, &first, &renamed));
    same.metadata.isbn = Some(Isbn::parse("9781593070212").unwrap());
    assert!(agree(&target, &first, &same));
    renamed.metadata.isbn.clone_from(&same.metadata.isbn);
    assert!(!agree(&target, &first, &renamed));

    // Against a series, a volume on one side only must be the target's.
    let unnumbered = book("Berserk", &[]);
    let third = candidate("googlebooks", "Berserk, Vol. 3", &[]);
    assert!(!agree(&unnumbered, &third, &series("Berserk", &[])));
    assert!(!agree(&unnumbered, &series("Berserk", &[]), &third));
    assert!(agree(&target, &series("Berserk", &[]), &third));
    // Against a book without number, it must not contradict the target.
    let mut work = candidate("openlibrary", "Dune", HERBERT);
    work.metadata.series_index = Some(1.0);
    let edition = candidate("googlebooks", "Dune: Deluxe Edition", HERBERT);
    assert!(agree(&book("Dune", HERBERT), &work, &edition));
    assert!(agree(&book("Dune", HERBERT), &edition, &work));
    let second = MatchTarget::new(
        BookMetadata {
            series_index: Some(2.0),
            ..local("Dune", HERBERT)
        },
        MediaKind::Book,
        None,
    );
    assert!(!agree(&second, &work, &edition));
    let untitled = Candidate {
        metadata: BookMetadata::default(),
        ..candidate("openlibrary", "", &[])
    };
    assert!(!agree(&unnumbered, &untitled, &untitled));
}

#[test]
fn test_candidate_volume_reads_index_then_title() {
    let mut indexed = candidate("openlibrary", "Dune Messiah", HERBERT);
    indexed.metadata.series_index = Some(2.0);
    assert_eq!(candidate_volume(&indexed), Some(2.0));
    assert_eq!(
        candidate_volume(&candidate("googlebooks", "Berserk T04", &[])),
        Some(4.0)
    );
    let mut numbered_series = series("Berserk", &[]);
    numbered_series.metadata.series_index = Some(1.0);
    assert_eq!(candidate_volume(&numbered_series), None);
}
