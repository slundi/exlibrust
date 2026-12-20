//! EPUB reading through the public API.

mod common;

use common::{TempDir, image, opf, write_epub, write_full_epub3, write_zip};
use exlibrust_core::{
    AnyRecord, BookFormat, BookRecord, EpubRecord, Error, Limits, MediaKind, open, open_with_limits,
};

#[test]
fn test_epub3_metadata_is_fully_mapped() {
    let dir = TempDir::new();
    let path = dir.join("dune.epub");
    write_full_epub3(&path);

    let record = EpubRecord::open(&path).unwrap();
    assert_eq!(record.path(), path);
    assert_eq!(record.format(), BookFormat::Epub);
    assert_eq!(record.media_kind(), MediaKind::Book);

    let metadata = record.metadata().unwrap();
    assert_eq!(metadata.title.as_deref(), Some("Dune"));
    assert_eq!(
        metadata.authors,
        ["Frank Herbert"],
        "illustrator is not an author"
    );
    assert_eq!(metadata.synopsis.as_deref(), Some("A desert planet."));
    assert_eq!(metadata.isbn.unwrap().as_isbn13(), "9780441013593");
    assert_eq!(metadata.language.as_deref(), Some("en"));
    assert_eq!(metadata.publisher.as_deref(), Some("Ace"));
    assert_eq!(metadata.series.as_deref(), Some("Dune Chronicles"));
    assert_eq!(metadata.series_index, Some(1.0));
    assert_eq!(metadata.tags, ["Science Fiction", "Classic"]);
    assert_eq!(
        record
            .epub()
            .metadata()
            .title()
            .map(|title| title.value().to_owned()),
        metadata.title
    );
}

#[test]
fn test_epub3_cover_image_property_wins_over_first_image() {
    let dir = TempDir::new();
    let path = dir.join("dune.epub");
    write_full_epub3(&path);

    let cover = EpubRecord::open(&path).unwrap().cover().unwrap().unwrap();
    assert_eq!(cover.media_type, "image/jpeg");
    assert_eq!(cover.data, image("cover"));
}

#[test]
fn test_epub2_calibre_series_and_meta_cover() {
    let dir = TempDir::new();
    let path = dir.join("epub2.epub");
    let metadata = r#"
    <dc:identifier id="uid" opf:scheme="ISBN">0441013597</dc:identifier>
    <dc:title>Dune Messiah</dc:title>
    <dc:creator opf:role="aut" opf:file-as="Herbert, Frank">Frank Herbert</dc:creator>
    <meta name="calibre:series" content="Dune"/>
    <meta name="calibre:series_index" content="2.0"/>
    <meta name="cover" content="cover-id"/>"#;
    let manifest = r#"
    <item id="first" href="first.gif" media-type="image/gif"/>
    <item id="cover-id" href="cover.png" media-type="image/png"/>"#;
    write_epub(
        &path,
        &opf("2.0", metadata, manifest),
        &[
            ("first.gif", &image("first")),
            ("cover.png", &image("cover")),
        ],
    );

    let record = EpubRecord::open(&path).unwrap();
    let metadata = record.metadata().unwrap();
    assert_eq!(metadata.title.as_deref(), Some("Dune Messiah"));
    assert_eq!(metadata.authors, ["Frank Herbert"]);
    assert_eq!(metadata.isbn.unwrap().as_isbn13(), "9780441013593");
    assert_eq!(metadata.series.as_deref(), Some("Dune"));
    assert_eq!(metadata.series_index, Some(2.0));
    assert_eq!(record.cover().unwrap().unwrap().data, image("cover"));
}

#[test]
fn test_cover_falls_back_to_first_image_then_none() {
    let dir = TempDir::new();
    let with_image = dir.join("image.epub");
    let manifest = r#"<item id="pic" href="pic.webp" media-type="image/webp"/>"#;
    write_epub(
        &with_image,
        &opf("3.0", "<dc:title>T</dc:title>", manifest),
        &[("pic.webp", &image("pic"))],
    );
    let cover = EpubRecord::open(&with_image)
        .unwrap()
        .cover()
        .unwrap()
        .unwrap();
    assert_eq!(
        (cover.media_type.as_str(), cover.data),
        ("image/webp", image("pic"))
    );

    let without_image = dir.join("text.epub");
    write_epub(
        &without_image,
        &opf("3.0", "<dc:title>T</dc:title>", ""),
        &[],
    );
    assert_eq!(
        EpubRecord::open(&without_image).unwrap().cover().unwrap(),
        None
    );
}

#[test]
fn test_creators_without_author_role_are_all_kept() {
    let dir = TempDir::new();
    let path = dir.join("editors.epub");
    let metadata = r##"
    <dc:title> </dc:title>
    <dc:creator id="a">Editor One</dc:creator>
    <meta refines="#a" property="role" scheme="marc:relators">edt</meta>
    <dc:creator id="b">Editor Two</dc:creator>
    <meta refines="#b" property="role" scheme="marc:relators">edt</meta>
    <meta property="belongs-to-collection" id="set">Not A Series</meta>
    <meta refines="#set" property="collection-type">set</meta>"##;
    write_epub(&path, &opf("3.0", metadata, ""), &[]);

    let metadata = EpubRecord::open(&path).unwrap().metadata().unwrap();
    assert_eq!(metadata.title, None, "blank title is dropped");
    assert_eq!(metadata.authors, ["Editor One", "Editor Two"]);
    assert_eq!(metadata.series, None, "a `set` collection is not a series");
    assert_eq!(metadata.isbn, None);
}

#[test]
fn test_open_dispatches_epub_even_when_mislabelled() {
    let dir = TempDir::new();
    let path = dir.join("actually-an-epub.cbz");
    write_full_epub3(&path);

    let record = open(&path).unwrap();
    assert!(matches!(record, AnyRecord::Epub(_)));
    assert_eq!(record.format(), BookFormat::Epub);
    assert_eq!(record.media_kind(), MediaKind::Book);
    assert_eq!(record.path(), path);
    assert_eq!(record.metadata().unwrap().title.as_deref(), Some("Dune"));
    assert!(record.cover().unwrap().is_some());
}

#[test]
fn test_epub_without_leading_mimetype_is_detected_by_extension() {
    let dir = TempDir::new();
    let path = dir.join("sloppy.epub");
    write_zip(
        &path,
        &[
            ("META-INF/container.xml", common::CONTAINER_XML.as_bytes()),
            (
                "OEBPS/content.opf",
                opf("3.0", "<dc:title>Sloppy</dc:title>", "").as_bytes(),
            ),
            ("OEBPS/chapter.xhtml", b"<html/>"),
            ("mimetype", b"application/epub+zip"),
        ],
    );
    assert_eq!(BookFormat::detect(&path).unwrap(), BookFormat::Epub);
    let metadata = open(&path).unwrap().metadata().unwrap();
    assert_eq!(metadata.title.as_deref(), Some("Sloppy"));
}

#[test]
fn test_epub_without_package_is_malformed() {
    let dir = TempDir::new();
    let path = dir.join("broken.epub");
    write_zip(
        &path,
        &[
            ("mimetype", b"application/epub+zip"),
            ("README", b"no container"),
        ],
    );
    assert!(matches!(
        EpubRecord::open(&path),
        Err(Error::Malformed { .. })
    ));
}

#[test]
fn test_epub_entry_size_limit_is_enforced_before_parsing() {
    let dir = TempDir::new();
    let path = dir.join("dune.epub");
    write_full_epub3(&path);
    let limits = Limits {
        max_entry_size: 16,
        ..Limits::DEFAULT
    };
    let error = open_with_limits(&path, limits).unwrap_err();
    assert!(matches!(
        error,
        Error::LimitExceeded {
            what: "entry size",
            max: 16,
            ..
        }
    ));
}

#[test]
fn test_publication_year_comes_from_the_publication_date() {
    let dir = TempDir::new();
    let epub2 = dir.join("dated2.epub");
    let metadata = r#"
    <dc:identifier id="uid">urn:uuid:dated</dc:identifier>
    <dc:title>Dated</dc:title>
    <dc:date opf:event="modification">2020-01-01</dc:date>
    <dc:date opf:event="publication">1969-05-01</dc:date>"#;
    write_epub(&epub2, &opf("2.0", metadata, ""), &[]);
    let year = EpubRecord::open(&epub2).unwrap().metadata().unwrap().year;
    assert_eq!(year, Some(1969));

    let epub3 = dir.join("dated3.epub");
    let metadata = r#"
    <dc:identifier id="uid">urn:uuid:dated</dc:identifier>
    <dc:title>Dated</dc:title>
    <dc:date>2001-09-11T00:00:00Z</dc:date>"#;
    write_epub(&epub3, &opf("3.0", metadata, ""), &[]);
    let year = EpubRecord::open(&epub3).unwrap().metadata().unwrap().year;
    assert_eq!(year, Some(2001));
}

#[test]
fn test_unknown_publication_dates_give_no_year() {
    let dir = TempDir::new();
    let calibre = dir.join("calibre.epub");
    let metadata = r#"
    <dc:identifier id="uid">urn:uuid:undated</dc:identifier>
    <dc:title>Undated</dc:title>
    <dc:date>0101-01-01T00:00:00+00:00</dc:date>"#;
    write_epub(&calibre, &opf("3.0", metadata, ""), &[]);
    assert_eq!(
        EpubRecord::open(&calibre).unwrap().metadata().unwrap().year,
        None,
        "calibre's undefined date"
    );

    let full = dir.join("full.epub");
    write_full_epub3(&full);
    assert_eq!(
        EpubRecord::open(&full).unwrap().metadata().unwrap().year,
        None,
        "no dc:date"
    );
}
