//! EPUB content reading through the public API: reading order, table of
//! contents, chapters, resources, search and progress estimates.

mod common;

use common::{TempDir, write_reading_epub};
use exlibrust_core::{BlockKind, EpubRecord, Error, TocEntry, reading_fraction};

fn open(ncx: bool) -> (TempDir, EpubRecord, Vec<u8>) {
    let dir = TempDir::new();
    let path = dir.join("reading.epub");
    let picture = write_reading_epub(&path, ncx);
    let record = EpubRecord::open(&path).unwrap();
    (dir, record, picture)
}

fn entry(label: &str, depth: usize, chapter: usize, fragment: Option<&str>) -> TocEntry {
    TocEntry {
        label: label.to_owned(),
        depth,
        chapter: Some(chapter),
        fragment: fragment.map(str::to_owned),
    }
}

#[test]
fn test_chapters_follow_the_linear_spine() {
    let (_dir, record, _) = open(false);
    let chapters = record.chapters();
    let hrefs: Vec<&str> = chapters
        .iter()
        .map(|chapter| chapter.href.as_str())
        .collect();
    assert_eq!(hrefs, ["/OEBPS/text/c1.xhtml", "/OEBPS/text/c2.xhtml"]);
    assert_eq!(chapters[0].title.as_deref(), Some("Chapter One"));
    assert_eq!(chapters[1].title.as_deref(), Some("Chapter Two"));
    assert!(chapters.iter().all(|chapter| chapter.size > 0));
    let half = reading_fraction(&chapters, 1, 0.0);
    assert!(
        half > 0.5 && half < 0.8,
        "the first chapter is the longest: {half}"
    );
}

#[test]
fn test_table_of_contents_from_nav_and_ncx() {
    let expected = [
        entry("Chapter One", 0, 0, None),
        entry("Scene two", 1, 0, Some("scene2")),
        entry("Chapter Two", 0, 1, None),
    ];
    for ncx in [false, true] {
        let (_dir, record, _) = open(ncx);
        assert_eq!(record.toc(), expected, "ncx: {ncx}");
    }
}

#[test]
fn test_chapter_document_has_resolved_images_links_and_anchors() {
    let (_dir, record, picture) = open(false);
    let document = record.read_chapter(0).unwrap();
    assert!(!document.truncated);
    assert_eq!(document.blocks[0].kind, BlockKind::Heading(1));
    assert_eq!(
        document.blocks[1].plain_text(),
        "It was a quiet morning at the café\u{a0}Flore."
    );
    let BlockKind::Image { href, alt } = &document.blocks[2].kind else {
        panic!("expected an image: {:?}", document.blocks[2]);
    };
    assert_eq!(
        (href.as_str(), alt.as_str()),
        ("/OEBPS/images/pic.png", "A picture")
    );
    assert_eq!(record.read_resource(href).unwrap(), picture);
    assert_eq!(document.anchor("scene2"), Some(3));
    let link = document.blocks[4]
        .content
        .iter()
        .find_map(|inline| inline.link.clone())
        .unwrap();
    assert_eq!(link, "/OEBPS/text/c2.xhtml#end");
    let target = record.read_chapter(1).unwrap();
    assert_eq!(target.anchor("end"), Some(2));
}

#[test]
fn test_bad_chapter_and_resource_are_errors() {
    let (_dir, record, _) = open(false);
    assert!(matches!(
        record.read_chapter(2),
        Err(Error::PageOutOfRange { index: 2, count: 2 })
    ));
    assert!(matches!(
        record.read_resource("/OEBPS/images/missing.png#x"),
        Err(Error::Malformed { .. })
    ));
}

#[test]
fn test_search_spans_chapters_and_respects_the_limit() {
    let (_dir, record, _) = open(false);
    let hits = record.search("CAFE", 10).unwrap();
    let places: Vec<(usize, usize)> = hits.iter().map(|hit| (hit.chapter, hit.block)).collect();
    assert_eq!(places, [(0, 1), (1, 1)]);
    assert!(hits[0].snippet.contains("café"));
    assert_eq!(record.search("cafe", 1).unwrap().len(), 1);
    assert!(
        record.search("non-linear", 10).unwrap().is_empty(),
        "notes not in the reading order"
    );
}
