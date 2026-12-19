//! CBZ / CB7 / CBR reading through the public API.

mod common;

use std::path::Path;

use common::{TempDir, image, write_cb7, write_cbr, write_zip};
use exlibrust_core::{
    AnyRecord, BookFormat, BookRecord, ComicRecord, Error, Limits, MediaKind, ReadingDirection,
    open, open_with_limits,
};

const COMIC_INFO: &str = r#"<?xml version="1.0"?>
<ComicInfo>
  <Series>Berserk</Series>
  <Number>1</Number>
  <Writer>Kentaro Miura</Writer>
  <LanguageISO>ja</LanguageISO>
  <Manga>YesAndRightToLeft</Manga>
</ComicInfo>"#;

type Writer = fn(&Path, &[(&str, &[u8])]);

/// Every comic container with the file extension it is normally stored under.
fn containers() -> Vec<(BookFormat, &'static str, Writer)> {
    let mut containers: Vec<(BookFormat, &'static str, Writer)> = vec![
        (BookFormat::Cbz, "cbz", write_zip),
        (BookFormat::Cb7, "cb7", write_cb7),
    ];
    if cfg!(feature = "cbr") {
        containers.push((BookFormat::Cbr, "cbr", write_cbr));
    }
    containers
}

/// Pages deliberately out of order, plus junk that must be skipped.
fn manga_entries() -> Vec<(String, Vec<u8>)> {
    vec![
        ("vol1/page10.jpg".into(), image("10")),
        ("vol1/page2.PNG".into(), image("2")),
        ("vol1/page1.webp".into(), image("1")),
        ("__MACOSX/vol1/._page1.webp".into(), image("junk")),
        ("vol1/.DS_Store".into(), b"junk".to_vec()),
        ("vol1/notes.txt".into(), b"not a page".to_vec()),
        ("ComicInfo.xml".into(), COMIC_INFO.as_bytes().to_vec()),
    ]
}

fn write(writer: Writer, path: &Path, entries: &[(String, Vec<u8>)]) {
    let borrowed: Vec<(&str, &[u8])> = entries
        .iter()
        .map(|(name, data)| (name.as_str(), data.as_slice()))
        .collect();
    writer(path, &borrowed);
}

#[test]
fn test_every_container_lists_pages_in_natural_order() {
    for (format, extension, writer) in containers() {
        let dir = TempDir::new();
        let path = dir.join(&format!("berserk.{extension}"));
        write(writer, &path, &manga_entries());

        let record = ComicRecord::open(&path).unwrap();
        assert_eq!(record.format(), format);
        assert_eq!(record.path(), path);
        assert_eq!(
            record.page_names(),
            ["vol1/page1.webp", "vol1/page2.PNG", "vol1/page10.jpg"],
            "{format}"
        );
        assert_eq!(record.page_count(), 3);

        let page = record.read_page(2).unwrap();
        assert_eq!(
            (page.media_type, page.data),
            ("image/jpeg", image("10")),
            "{format}"
        );
    }
}

#[test]
fn test_every_container_reads_comic_info_and_cover() {
    for (format, extension, writer) in containers() {
        let dir = TempDir::new();
        let path = dir.join(&format!("berserk.{extension}"));
        write(writer, &path, &manga_entries());

        let record = open(&path).unwrap();
        assert!(matches!(record, AnyRecord::Comic(_)), "{format}");
        assert_eq!(record.media_kind(), MediaKind::Manga);

        let metadata = record.metadata().unwrap();
        assert_eq!(metadata.title.as_deref(), Some("Berserk #1"), "{format}");
        assert_eq!(metadata.authors, ["Kentaro Miura"]);
        assert_eq!(metadata.language.as_deref(), Some("ja"));

        let cover = record.cover().unwrap().unwrap();
        assert_eq!(
            (cover.media_type.as_str(), cover.data),
            ("image/webp", image("1")),
            "{format}"
        );

        let AnyRecord::Comic(comic) = record else {
            unreachable!()
        };
        assert_eq!(comic.reading_direction(), ReadingDirection::RightToLeft);
    }
}

#[test]
fn test_mislabelled_archive_uses_real_container() {
    let dir = TempDir::new();
    let path = dir.join("actually-a-zip.cbr");
    write_zip(&path, &[("01.jpg", &image("1"))]);
    let record = open(&path).unwrap();
    assert_eq!(record.format(), BookFormat::Cbz);
    assert_eq!(record.cover().unwrap().unwrap().data, image("1"));
}

#[test]
fn test_comic_without_comic_info_is_left_to_right_comic() {
    let dir = TempDir::new();
    let path = dir.join("plain.cbz");
    write_zip(&path, &[("1.png", &image("1"))]);
    let record = ComicRecord::open(&path).unwrap();
    assert_eq!(record.media_kind(), MediaKind::Comic);
    assert_eq!(record.reading_direction(), ReadingDirection::LeftToRight);
    assert_eq!(record.metadata().unwrap(), Default::default());
}

#[test]
fn test_malformed_or_oversized_comic_info_is_ignored() {
    let dir = TempDir::new();
    let malformed = dir.join("malformed.cbz");
    write_zip(
        &malformed,
        &[
            ("1.png", &image("1")),
            ("ComicInfo.xml", b"<ComicInfo><Title>"),
        ],
    );
    let record = ComicRecord::open(&malformed).unwrap();
    assert_eq!(record.metadata().unwrap(), Default::default());

    let oversized = dir.join("oversized.cbz");
    write_zip(&oversized, &[("ComicInfo.xml", COMIC_INFO.as_bytes())]);
    let limits = Limits {
        max_metadata_size: 8,
        ..Limits::DEFAULT
    };
    let record = ComicRecord::open_with_limits(&oversized, limits).unwrap();
    assert_eq!(record.media_kind(), MediaKind::Comic);
}

#[test]
fn test_empty_archive_has_no_cover() {
    let dir = TempDir::new();
    let path = dir.join("empty.cb7");
    write_cb7(&path, &[("readme.txt", b"no pages")]);
    let record = ComicRecord::open(&path).unwrap();
    assert_eq!(record.page_count(), 0);
    assert_eq!(record.cover().unwrap(), None);
}

#[test]
fn test_read_page_out_of_range() {
    let dir = TempDir::new();
    let path = dir.join("one.cbz");
    write_zip(&path, &[("1.png", &image("1"))]);
    let error = ComicRecord::open(&path).unwrap().read_page(1).unwrap_err();
    assert!(matches!(
        error,
        Error::PageOutOfRange { index: 1, count: 1 }
    ));
    assert_eq!(
        error.to_string(),
        "page 1 out of range (the comic has 1 pages)"
    );
}

#[test]
fn test_entry_count_limit_is_enforced_for_every_container() {
    for (format, extension, writer) in containers() {
        let dir = TempDir::new();
        let path = dir.join(&format!("many.{extension}"));
        write(writer, &path, &manga_entries());
        let limits = Limits {
            max_entries: 3,
            ..Limits::DEFAULT
        };
        let error = open_with_limits(&path, limits).unwrap_err();
        assert!(
            matches!(
                error,
                Error::LimitExceeded {
                    what: "entry count",
                    max: 3,
                    ..
                }
            ),
            "{format}: {error}"
        );
    }
}

#[test]
fn test_entry_size_limit_is_enforced_for_every_container() {
    for (format, extension, writer) in containers() {
        let dir = TempDir::new();
        let path = dir.join(&format!("big.{extension}"));
        write(writer, &path, &[("1.jpg".into(), vec![0; 64])]);
        let limits = Limits {
            max_entry_size: 32,
            ..Limits::DEFAULT
        };
        let record = ComicRecord::open_with_limits(&path, limits).unwrap();
        let error = record.read_page(0).unwrap_err();
        assert!(
            matches!(
                error,
                Error::LimitExceeded {
                    what: "entry size",
                    actual: 64,
                    max: 32,
                    ..
                }
            ),
            "{format}: {error}"
        );
    }
}

#[test]
fn test_path_traversal_entries_are_skipped() {
    let dir = TempDir::new();
    let path = dir.join("evil.cbz");
    write_zip(
        &path,
        &[
            ("../../../tmp/evil.jpg", &image("evil")),
            ("./01.jpg", &image("1")),
        ],
    );
    let record = ComicRecord::open(&path).unwrap();
    assert_eq!(record.page_names(), ["./01.jpg"]);
    assert_eq!(record.read_page(0).unwrap().data, image("1"));
}

#[test]
fn test_unsupported_and_corrupt_files() {
    let dir = TempDir::new();
    let text = dir.join("notes.cbz");
    std::fs::write(&text, "just text").unwrap();
    assert!(matches!(open(&text), Err(Error::UnsupportedFormat(_))));

    let corrupt = dir.join("corrupt.cbz");
    std::fs::write(&corrupt, b"PK\x03\x04 truncated garbage").unwrap();
    assert!(matches!(open(&corrupt), Err(Error::Malformed { .. })));

    let corrupt_7z = dir.join("corrupt.cb7");
    std::fs::write(&corrupt_7z, b"7z\xbc\xaf\x27\x1c garbage").unwrap();
    assert!(matches!(open(&corrupt_7z), Err(Error::Malformed { .. })));

    assert!(matches!(open(&dir.join("missing.cbz")), Err(Error::Io(_))));
}

#[cfg(feature = "cbr")]
#[test]
fn test_corrupt_rar_is_malformed() {
    let dir = TempDir::new();
    let path = dir.join("corrupt.cbr");
    std::fs::write(&path, b"Rar!\x1a\x07\x00 garbage").unwrap();
    assert!(matches!(open(&path), Err(Error::Malformed { .. })));
}

#[cfg(not(feature = "cbr"))]
#[test]
fn test_rar_without_feature_is_disabled() {
    let dir = TempDir::new();
    let path = dir.join("book.cbr");
    write_cbr(&path, &[("1.jpg", &image("1"))]);
    assert!(matches!(
        open(&path),
        Err(Error::FeatureDisabled { feature: "cbr", .. })
    ));
}
