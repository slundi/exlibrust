//! The `serde` feature: the data types front-ends send over IPC, written
//! with the slugs the CLI JSON uses and read back.
#![cfg(feature = "serde")]

mod common;

use std::{collections::BTreeSet, fs};

use common::{TempDir, write_simple_epub};
use exlibrust_core::{
    BookFormat, BookId, BookMetadata, BookQuery, Candidate, Confidence, DeviceProfile, Document,
    Duplicate, DuplicateReason, FieldSet, ImageChoice, ImportOptions, Isbn, Library, LibraryMode,
    MediaKind, Position, QualityReason, ScanStage, SendOptions, SortKey, Spreads,
    library::{BulkEdit, Edit},
    matching::{MatchTarget, rank},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

/// `value` as JSON, then read back.
fn round_trip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(value: &T) -> Value {
    let written = serde_json::to_value(value).unwrap();
    let read: T = serde_json::from_value(written.clone()).unwrap();
    assert_eq!(&read, value);
    written
}

#[test]
fn test_enums_use_the_cli_slugs() {
    assert_eq!(round_trip(&MediaKind::Manga), json!("manga"));
    assert_eq!(round_trip(&BookFormat::Cb7), json!("cb7"));
    assert_eq!(round_trip(&Confidence::ExactCopy), json!("exact_copy"));
    assert_eq!(round_trip(&SortKey::Added), json!("added"));
    assert_eq!(round_trip(&ScanStage::Signatures), json!("signatures"));
    assert_eq!(round_trip(&ImageChoice::CoverOnly), json!("cover_only"));
    assert_eq!(
        round_trip(&ImageChoice::Only(BTreeSet::from(["a.png".to_owned()]))),
        json!({ "only": ["a.png"] })
    );
}

#[test]
fn test_quality_reasons_are_tagged_like_the_cli() {
    assert_eq!(
        round_trip(&QualityReason::Format {
            format: BookFormat::Epub,
            epub_version: Some(3),
        }),
        json!({ "reason": "format", "format": "epub", "epub_version": 3 })
    );
    assert_eq!(
        round_trip(&QualityReason::MissingFile),
        json!({ "reason": "missing_file" })
    );
}

#[test]
fn test_isbn_is_its_thirteen_digits_and_is_validated() {
    let isbn = Isbn::parse("0-306-40615-2").unwrap();
    assert_eq!(round_trip(&isbn), json!("9780306406157"));
    let from_isbn10: Isbn = serde_json::from_value(json!("0306406152")).unwrap();
    assert_eq!(from_isbn10, isbn);
    assert!(serde_json::from_value::<Isbn>(json!("9780306406158")).is_err());
    assert!(serde_json::from_value::<Isbn>(json!(42)).is_err());
}

#[test]
fn test_field_sets_are_lists_of_names() {
    let set = FieldSet::ISBN | FieldSet::TITLE | FieldSet::SERIES;
    assert_eq!(round_trip(&set), json!(["title", "series", "isbn"]));
    assert_eq!(round_trip(&FieldSet::EMPTY), json!([]));
    assert_eq!(round_trip(&FieldSet::ALL).as_array().unwrap().len(), 9);
    let error = serde_json::from_value::<FieldSet>(json!(["title", "cover"])).unwrap_err();
    assert!(error.to_string().contains("cover"), "{error}");
}

#[test]
fn test_books_from_a_library_round_trip() {
    let dir = TempDir::new();
    let sources = dir.join("sources");
    fs::create_dir_all(&sources).unwrap();
    write_simple_epub(
        &sources.join("dune.epub"),
        "Dune",
        "Frank Herbert",
        Some("9780441172719"),
    );
    let mut library = Library::create(&dir.join("library"), LibraryMode::Managed).unwrap();
    library
        .import(&[sources], &ImportOptions::default(), &|_| {})
        .unwrap();
    let summary = &library.books(&BookQuery::default()).unwrap()[0];
    let book = library.book(summary.id).unwrap();

    let written = round_trip(&book);
    assert_eq!(written["id"], json!(book.id.0));
    assert_eq!(written["media_kind"], json!("book"));
    assert_eq!(written["metadata"]["isbn"], json!("9780441172719"));
    assert_eq!(written["files"][0]["format"], json!("epub"));
    assert_eq!(written["locked"], json!([]));
    assert_eq!(round_trip(summary)["title"], json!("Dune"));
}

#[test]
fn test_what_front_ends_send_back_is_read() {
    let query: BookQuery =
        serde_json::from_value(json!({ "search": "dune", "sort": "author", "descending": true }))
            .unwrap();
    assert_eq!(query.sort, SortKey::Author);
    round_trip(&query);

    let edit = BulkEdit {
        series: Edit::Set("Berserk".into()),
        year: Edit::Clear,
        renumber_from: Some(1.0),
        add_tags: vec!["manga".into()],
        ..Default::default()
    };
    let written = round_trip(&edit);
    assert_eq!(written["series"], json!({ "set": "Berserk" }));
    assert_eq!(written["authors"], json!("keep"));
    assert_eq!(written["year"], json!("clear"));

    round_trip(&SendOptions {
        optimise: false,
        images: ImageChoice::CoverOnly,
        force: true,
    });
    round_trip(&BookMetadata {
        title: Some("Dune".into()),
        series_index: Some(1.5),
        ..Default::default()
    });
}

#[test]
fn test_reader_and_device_types_round_trip() {
    round_trip(&Position {
        chapter: 2,
        offset: 14,
    });
    round_trip(&Spreads {
        page_count: 20,
        double: true,
    });
    round_trip(&BookId(3));
    let kobo = DeviceProfile::preset("kobo").unwrap();
    assert_eq!(round_trip(&kobo)["formats"][0], json!("epub"));
    let document = Document::from_synopsis("<p>A <b>desert</b> planet.</p>");
    let written = round_trip(&document);
    assert_eq!(written["blocks"][0]["kind"], json!("paragraph"));
}

#[test]
fn test_candidates_and_scores_are_written() {
    let target = MatchTarget::new(
        BookMetadata {
            title: Some("Dune".into()),
            ..Default::default()
        },
        MediaKind::Book,
        None,
    );
    let candidate = Candidate {
        provider: "openlibrary",
        provider_id: "/works/OL893414W".into(),
        metadata: BookMetadata {
            title: Some("Dune".into()),
            ..Default::default()
        },
        cover_url: None,
    };
    let ranked = rank(&target, vec![candidate]);
    let written = serde_json::to_value(&ranked[0]).unwrap();
    assert_eq!(written["candidate"]["provider"], json!("openlibrary"));
    assert_eq!(written["score"]["title"], json!(1.0));
    assert_eq!(written["score"]["isbn"], Value::Null);
}

#[test]
fn test_library_mode_and_import_duplicates_use_the_cli_slugs() {
    assert_eq!(round_trip(&LibraryMode::Referenced), json!("referenced"));
    let duplicate = Duplicate {
        path: "/books/dune.epub".into(),
        existing: BookId(3),
        reason: DuplicateReason::SameTitleAndAuthor,
    };
    assert_eq!(
        round_trip(&duplicate),
        json!({ "path": "/books/dune.epub", "existing": 3, "reason": "same_title_and_author" })
    );
}
