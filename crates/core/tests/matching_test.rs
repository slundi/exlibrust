//! Matching library books against provider candidates through the public
//! API: target, ranking, automatic choice, merge into the library with
//! locked fields kept.

mod common;

use std::fs;

use common::{TempDir, image, write_simple_epub, write_zip};
use exlibrust_core::{
    BookMetadata, Candidate, FieldSet, ImportOptions, Isbn, Library, LibraryMode, MediaKind,
    SearchQuery,
    matching::{MatchTarget, auto_pick, combine, rank},
};

/// A library holding the files written by `write` into `sources/`.
fn library(dir: &TempDir, write: impl FnOnce(&std::path::Path)) -> Library {
    let sources = dir.join("sources");
    fs::create_dir_all(&sources).unwrap();
    write(&sources);
    let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();
    let report = library
        .import(&[sources], &ImportOptions::default(), &|_| {})
        .unwrap();
    assert_eq!(report.added.len(), 1, "{report:?}");
    library
}

fn candidate(provider: &'static str, metadata: BookMetadata) -> Candidate {
    Candidate {
        provider,
        provider_id: "id".into(),
        metadata,
        cover_url: None,
    }
}

#[test]
fn test_book_match_fills_the_library_and_keeps_locked_fields() {
    let dir = TempDir::new();
    let mut library = library(&dir, |sources| {
        write_simple_epub(&sources.join("dune.epub"), "Dune", "Herbert, Frank", None);
    });
    let id = library.books(&Default::default()).unwrap()[0].id;
    library.set_locked(id, FieldSet::LANGUAGE).unwrap();

    let target = MatchTarget::from_book(&library.book(id).unwrap());
    assert_eq!(target.kind, MediaKind::Book);
    assert_eq!(
        target.search_query(),
        Some(SearchQuery::Text {
            title: "Dune".into(),
            author: Some("Herbert, Frank".into())
        })
    );

    // As OpenLibrary (a work) and Google Books (an edition) answer.
    let work = BookMetadata {
        title: Some("Dune".into()),
        authors: vec!["Frank Herbert".into()],
        series: Some("Dune".into()),
        series_index: Some(1.0),
        year: Some(1965),
        ..BookMetadata::default()
    };
    let edition = BookMetadata {
        title: Some("Dune: Deluxe Edition".into()),
        authors: vec!["Frank Herbert".into()],
        synopsis: Some("Set on the desert planet Arrakis…".into()),
        isbn: Some(Isbn::parse("9780441172719").unwrap()),
        language: Some("fr".into()),
        publisher: Some("Ace".into()),
        year: Some(2005),
        ..BookMetadata::default()
    };
    let messiah = BookMetadata {
        title: Some("Dune Messiah".into()),
        authors: vec!["Frank Herbert".into()],
        series_index: Some(2.0),
        ..BookMetadata::default()
    };
    let ranked = rank(
        &target,
        [
            candidate("openlibrary", work),
            candidate("openlibrary", messiah),
            candidate("googlebooks", edition),
        ],
    );
    let chosen = auto_pick(&target, &ranked).expect("a certain match");
    assert_eq!(chosen.candidate.provider, "openlibrary");
    assert_eq!(chosen.priority, 0);

    let merged = combine(&target, &ranked, chosen);
    let changed = library.merge_metadata(id, &merged).unwrap();
    assert!(changed.contains(FieldSet::SYNOPSIS));
    assert!(!changed.contains(FieldSet::LANGUAGE));
    let book = library.book(id).unwrap();
    let metadata = &book.metadata;
    assert_eq!(metadata.title.as_deref(), Some("Dune"));
    assert_eq!(metadata.authors, ["Frank Herbert"]);
    assert_eq!(metadata.series.as_deref(), Some("Dune"));
    assert_eq!(metadata.series_index, Some(1.0));
    assert_eq!(metadata.year, Some(1965));
    assert_eq!(metadata.publisher.as_deref(), Some("Ace"));
    assert_eq!(metadata.isbn, Some(Isbn::parse("9780441172719").unwrap()));
    assert_eq!(metadata.language.as_deref(), Some("en"), "locked");
}

#[test]
fn test_manga_volume_from_the_file_name_numbers_the_series() {
    let dir = TempDir::new();
    let mut library = library(&dir, |sources| {
        let info = "<ComicInfo><Title>Berserk T03</Title><Writer>Kentaro Miura</Writer>\
                    <Manga>YesAndRightToLeft</Manga></ComicInfo>";
        write_zip(
            &sources.join("Berserk T03.cbz"),
            &[
                ("01.png", &image("page")),
                ("ComicInfo.xml", info.as_bytes()),
            ],
        );
    });
    let id = library.books(&Default::default()).unwrap()[0].id;
    let target = MatchTarget::from_book(&library.book(id).unwrap());
    assert_eq!(target.kind, MediaKind::Manga);
    assert_eq!(target.volume, Some(3.0));
    assert_eq!(
        target.search_query(),
        Some(SearchQuery::Text {
            title: "Berserk".into(),
            author: Some("Kentaro Miura".into())
        })
    );

    // As AniList, MangaDex and Jikan answer: series.
    let series = |authors: &[&str], synopsis: Option<&str>| BookMetadata {
        title: Some("Berserk".into()),
        series: Some("Berserk".into()),
        authors: authors.iter().map(|author| (*author).to_owned()).collect(),
        synopsis: synopsis.map(str::to_owned),
        tags: vec!["Action".into()],
        year: Some(1989),
        ..BookMetadata::default()
    };
    let ranked = rank(
        &target,
        [
            candidate("anilist", series(&["Kentarou Miura", "Studio Gaga"], None)),
            candidate("mangadex", series(&["Miura Kentarou"], Some("Guts…"))),
            candidate("jikan", series(&["Kentarou Miura"], Some("Later"))),
        ],
    );
    let chosen = auto_pick(&target, &ranked).expect("a certain match");
    assert_eq!(chosen.candidate.provider, "anilist");
    let merged = combine(&target, &ranked, chosen);
    library.merge_metadata(id, &merged).unwrap();

    let metadata = library.book(id).unwrap().metadata;
    assert_eq!(metadata.title.as_deref(), Some("Berserk T03"), "kept");
    assert_eq!(metadata.series.as_deref(), Some("Berserk"));
    assert_eq!(metadata.series_index, Some(3.0));
    assert_eq!(metadata.synopsis.as_deref(), Some("Guts…"));
    assert_eq!(metadata.tags, ["Action"]);
    assert_eq!(
        metadata.year, None,
        "a series start is not the volume's year"
    );
}

#[test]
fn test_unsure_matches_are_left_to_the_user() {
    let target = MatchTarget::new(
        BookMetadata {
            title: Some("Berserk".into()),
            ..BookMetadata::default()
        },
        MediaKind::Manga,
        None,
    );
    let ranked = rank(
        &target,
        [candidate(
            "anilist",
            BookMetadata {
                title: Some("Berserk".into()),
                series: Some("Berserk".into()),
                authors: vec!["Kentarou Miura".into()],
                ..BookMetadata::default()
            },
        )],
    );
    assert_eq!(ranked[0].score.total, 1.0);
    assert!(
        auto_pick(&target, &ranked).is_none(),
        "no author to confirm"
    );
}
