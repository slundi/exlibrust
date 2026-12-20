//! Tests of the OPF rewrite and the `dcterms:modified` timestamp.

use std::time::{Duration, UNIX_EPOCH};

use super::{opf::rewrite, timestamp};
use crate::{BookMetadata, Isbn};

const MODIFIED: &str = "2026-12-20T10:00:00Z";

const EPUB3: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="uid">urn:uuid:1234</dc:identifier>
    <dc:identifier>urn:isbn:0-306-40615-2</dc:identifier>
    <dc:title id="t1">Old title</dc:title>
    <meta refines="#t1" property="title-type">main</meta>
    <dc:creator id="a1">Old Author</dc:creator>
    <meta refines="#a1" property="role" scheme="marc:relators">aut</meta>
    <dc:creator id="i1">Ian Illustrator</dc:creator>
    <meta refines="#i1" property="role" scheme="marc:relators">ill</meta>
    <dc:language>fr</dc:language>
    <dc:publisher>Old House</dc:publisher>
    <dc:description>Old synopsis</dc:description>
    <dc:subject>old tag</dc:subject>
    <!-- keep me -->
    <dc:rights>All rights reserved</dc:rights>
    <meta property="belongs-to-collection" id="c1">Old Saga</meta>
    <meta refines="#c1" property="collection-type">series</meta>
    <meta refines="#c1" property="group-position">3</meta>
    <meta property="belongs-to-collection" id="c2">Box set</meta>
    <meta refines="#c2" property="collection-type">set</meta>
    <meta name="calibre:series" content="Old Saga"/>
    <meta name="calibre:series_index" content="3"/>
    <meta name="cover" content="cover-image"/>
    <meta property="dcterms:modified">2020-01-01T00:00:00Z</meta>
  </metadata>
  <manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/></manifest>
  <spine><itemref idref="c"/></spine>
</package>"##;

fn metadata() -> BookMetadata {
    BookMetadata {
        title: Some("Dune & Co".into()),
        authors: vec!["Frank Herbert".into(), "Brian <Herbert>".into()],
        synopsis: Some("Spice \"must\" flow.".into()),
        isbn: Some(Isbn::parse("9780441013593").unwrap()),
        language: Some("en".into()),
        publisher: Some("Ace".into()),
        series: Some("Dune".into()),
        series_index: Some(1.5),
        tags: vec!["sf".into(), "classic".into()],
        year: None,
    }
}

fn rewritten(xml: &str, metadata: &BookMetadata) -> String {
    let output = String::from_utf8(rewrite(xml.as_bytes(), metadata, MODIFIED).unwrap()).unwrap();
    // Still well-formed.
    let mut reader = quick_xml::Reader::from_str(&output);
    while reader.read_event().unwrap() != quick_xml::events::Event::Eof {}
    output
}

#[test]
fn test_epub3_managed_elements_are_replaced_and_the_rest_kept() {
    let output = rewritten(EPUB3, &metadata());
    for gone in [
        "Old title",
        "title-type",
        "Old Author",
        "#a1",
        ">fr<",
        "Old House",
        "Old synopsis",
        "old tag",
        "Old Saga",
        "0-306-40615-2",
        "2020-01-01",
    ] {
        assert!(!output.contains(gone), "{gone} should be gone:\n{output}");
    }
    for kept in [
        "<dc:identifier id=\"uid\">urn:uuid:1234</dc:identifier>",
        "Ian Illustrator",
        "<meta refines=\"#i1\" property=\"role\" scheme=\"marc:relators\">ill</meta>",
        "<!-- keep me -->",
        "<dc:rights>All rights reserved</dc:rights>",
        "Box set",
        "<meta refines=\"#c2\" property=\"collection-type\">set</meta>",
        "<meta name=\"cover\" content=\"cover-image\"/>",
        "<manifest>",
    ] {
        assert!(output.contains(kept), "{kept} should be kept:\n{output}");
    }
    for added in [
        "<dc:title>Dune &amp; Co</dc:title>",
        "<dc:creator id=\"exlibrust-creator-1\">Frank Herbert</dc:creator>",
        "<meta refines=\"#exlibrust-creator-2\" property=\"role\" scheme=\"marc:relators\">aut</meta>",
        "Brian &lt;Herbert&gt;",
        "<dc:language>en</dc:language>",
        "<dc:publisher>Ace</dc:publisher>",
        "<dc:identifier>urn:isbn:9780441013593</dc:identifier>",
        "<dc:description>Spice &quot;must&quot; flow.</dc:description>",
        "<dc:subject>sf</dc:subject>",
        "<dc:subject>classic</dc:subject>",
        "<meta property=\"belongs-to-collection\" id=\"exlibrust-series\">Dune</meta>",
        "<meta refines=\"#exlibrust-series\" property=\"group-position\">1.5</meta>",
        "<meta name=\"calibre:series_index\" content=\"1.5\"/>",
        "<meta property=\"dcterms:modified\">2026-12-20T10:00:00Z</meta>",
    ] {
        assert!(output.contains(added), "{added} should be added:\n{output}");
    }
    assert!(
        output.contains("\n    <dc:subject>sf</dc:subject>"),
        "indented like the others"
    );
    assert!(output.contains("</dc:subject>\n    <meta") || output.contains("\n  </metadata>"));
}

#[test]
fn test_rewriting_twice_gives_the_same_document() {
    let once = rewritten(EPUB3, &metadata());
    assert_eq!(rewritten(&once, &metadata()), once);
}

#[test]
fn test_empty_fields_keep_title_and_language_and_remove_the_rest() {
    let output = rewritten(EPUB3, &BookMetadata::default());
    assert!(
        output.contains("Old title") && output.contains(">fr<"),
        "required elements kept"
    );
    assert!(!output.contains("Old Author") && !output.contains("Old House"));
    assert!(!output.contains("dc:subject") && !output.contains("calibre:series"));
    assert!(!output.contains("isbn"));
    assert!(
        output.contains("Ian Illustrator"),
        "non-author creators stay"
    );
}

const EPUB2: &str = r##"<?xml version="1.0"?>
<package version="2.0" xmlns="http://www.idpf.org/2007/opf" unique-identifier="BookId">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf"><dc:title>Old</dc:title><dc:creator opf:role="aut">Old Author</dc:creator><dc:creator opf:role="edt">Ed Editor</dc:creator><dc:identifier id="BookId" opf:scheme="ISBN">urn:isbn:9780306406157</dc:identifier><meta name="calibre:series" content="Old"/></metadata>
<manifest/>
</package>"##;

#[test]
fn test_epub2_uses_opf_roles_and_updates_an_isbn_unique_identifier() {
    let output = rewritten(EPUB2, &metadata());
    assert!(output.contains("<dc:creator opf:role=\"aut\">Frank Herbert</dc:creator>"));
    assert!(output.contains("Ed Editor") && !output.contains("Old Author"));
    assert!(
        output.contains(
            "<dc:identifier id=\"BookId\" opf:scheme=\"ISBN\">urn:isbn:9780441013593</dc:identifier>"
        ),
        "{output}"
    );
    assert_eq!(
        output.matches("dc:identifier>").count(),
        1,
        "no second ISBN"
    );
    assert!(!output.contains("belongs-to-collection"), "EPUB 3 only");
    assert!(output.contains("<meta name=\"calibre:series\" content=\"Dune\"/>"));
    assert!(!output.contains("dcterms:modified"));
    assert!(
        output.contains("\n    <dc:title>Dune &amp; Co</dc:title>"),
        "default indentation"
    );
    assert!(output.contains("\n</metadata>"));

    let without_isbn = rewritten(EPUB2, &BookMetadata::default());
    assert!(
        without_isbn.contains("urn:isbn:9780306406157"),
        "the unique identifier stays"
    );
}

#[test]
fn test_missing_dc_namespace_is_declared_and_empty_metadata_is_filled() {
    let package =
        r##"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata/></package>"##;
    let output = rewritten(package, &metadata());
    assert!(output.contains("<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">"));
    assert!(
        output.contains("<dc:title>Dune &amp; Co</dc:title>") && output.contains("</metadata>")
    );

    let prefixed = r##"<opf:package xmlns:opf="http://www.idpf.org/2007/opf" xmlns:d="http://purl.org/dc/elements/1.1/" version="3.0"><opf:metadata><d:title>Old</d:title><opf:meta property="dcterms:modified"/></opf:metadata></opf:package>"##;
    let output = rewritten(prefixed, &metadata());
    assert!(output.contains("<d:title>Dune &amp; Co</d:title>") && !output.contains(">Old<"));
    assert!(output.contains("<opf:meta property=\"belongs-to-collection\""));
    assert!(
        output.contains("<opf:meta property=\"dcterms:modified\"/>"),
        "empty: kept as is"
    );
}

#[test]
fn test_broken_packages_are_errors() {
    assert!(rewrite(b"<package><manifest/></package>", &metadata(), MODIFIED).is_err());
    assert!(
        rewrite(
            b"<package><metadata><dc:title>x</metadata>",
            &metadata(),
            MODIFIED
        )
        .is_err()
    );
    assert!(rewrite(b"<package><metadata>", &metadata(), MODIFIED).is_err());
}

#[test]
fn test_timestamp_is_utc_iso_8601() {
    assert_eq!(timestamp(UNIX_EPOCH), "1970-01-01T00:00:00Z");
    let leap_day = UNIX_EPOCH + Duration::from_secs(951_782_400 + 3_723);
    assert_eq!(timestamp(leap_day), "2000-02-29T01:02:03Z");
    assert_eq!(
        timestamp(UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
        "2023-11-14T22:13:20Z"
    );
    assert_eq!(
        timestamp(UNIX_EPOCH - Duration::from_secs(5)),
        "1970-01-01T00:00:00Z"
    );
}

const DATED: &str = r##"<?xml version="1.0"?>
<package version="2.0" xmlns="http://www.idpf.org/2007/opf">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf"><dc:title>Old</dc:title><dc:date opf:event="publication">1965-08-01</dc:date><dc:date opf:event="modification">2020-01-01</dc:date><dc:date>1966</dc:date></metadata>
<manifest/>
</package>"##;

fn with_year(year: Option<i32>) -> BookMetadata {
    BookMetadata {
        year,
        ..Default::default()
    }
}

#[test]
fn test_publication_date_of_the_same_year_is_kept_whole() {
    let output = rewritten(DATED, &with_year(Some(1965)));
    assert!(output.contains("<dc:date>1965-08-01</dc:date>"), "{output}");
    assert_eq!(rewritten(&output, &with_year(Some(1965))), output, "stable");
    assert!(
        output.contains("<dc:date opf:event=\"modification\">2020-01-01</dc:date>"),
        "other events stay"
    );
    assert!(
        !output.contains(">1966<"),
        "second publication date dropped"
    );
    assert_eq!(output.matches("<dc:date").count(), 2, "{output}");
}

#[test]
fn test_publication_date_of_another_year_is_replaced_by_the_year() {
    let output = rewritten(DATED, &with_year(Some(1984)));
    assert!(output.contains("<dc:date>1984</dc:date>"), "{output}");
    assert!(!output.contains("1965") && !output.contains(">1966<"));
    assert!(output.contains("2020-01-01"), "modification date stays");
    assert_eq!(rewritten(&output, &with_year(Some(1984))), output);
}

#[test]
fn test_no_year_removes_publication_dates_only() {
    let output = rewritten(DATED, &with_year(None));
    assert!(!output.contains("1965") && !output.contains(">1966<"));
    assert!(output.contains("<dc:date opf:event=\"modification\">2020-01-01</dc:date>"));
}

#[test]
fn test_year_is_added_to_an_epub3_package() {
    let output = rewritten(EPUB3, &with_year(Some(2001)));
    assert!(output.contains("<dc:date>2001</dc:date>"), "{output}");
}
