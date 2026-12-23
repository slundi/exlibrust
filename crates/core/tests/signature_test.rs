//! Content signatures through the public API: the same text or the same
//! scans in different files are found by the duplicate finder.

mod common;

use std::{fs, io::Cursor, path::Path};

use common::{CONTAINER_XML, TempDir, write_zip};
use exlibrust_core::{
    BookId, Confidence, DuplicateGroup, ImportOptions, Library, LibraryMode, Limits, ScanStage,
};

const VOCABULARY: [&str; 24] = [
    "spice", "desert", "worm", "water", "sand", "house", "duke", "planet", "storm", "knife",
    "voice", "fear", "mind", "sun", "night", "path", "stone", "wind", "dream", "blood", "river",
    "song", "crown", "ash",
];

/// `count` pseudo-random words, the same for the same `seed`.
fn words(seed: u64, count: usize) -> Vec<&'static str> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..count)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            VOCABULARY[usize::try_from(state % 24).unwrap()]
        })
        .collect()
}

/// An EPUB whose reading order holds `chapters` (paragraph text each).
fn write_text_epub(path: &Path, title: &str, author: &str, chapters: &[String]) {
    let manifest: String = (0..chapters.len())
        .map(|index| {
            format!(
                r#"<item id="c{index}" href="c{index}.xhtml" media-type="application/xhtml+xml"/>"#
            )
        })
        .collect();
    let spine: String = (0..chapters.len())
        .map(|index| format!(r#"<itemref idref="c{index}"/>"#))
        .collect();
    let package = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="uid">urn:uuid:{title}</dc:identifier>
    <dc:title>{title}</dc:title><dc:creator>{author}</dc:creator><dc:language>en</dc:language>
  </metadata>
  <manifest>{manifest}</manifest>
  <spine>{spine}</spine>
</package>"#
    );
    let documents: Vec<(String, String)> = chapters
        .iter()
        .enumerate()
        .map(|(index, text)| {
            (
                format!("OEBPS/c{index}.xhtml"),
                format!(
                    r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml"><head><title>{index}</title></head>
<body><h1>Chapter {index}</h1><p>{text}</p></body></html>"#
                ),
            )
        })
        .collect();
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER_XML.as_bytes()),
        ("OEBPS/content.opf", package.as_bytes()),
    ];
    entries.extend(
        documents
            .iter()
            .map(|(name, content)| (name.as_str(), content.as_bytes())),
    );
    write_zip(path, &entries);
}

/// A grey page made of 9×8 cells of seeded brightness: resizing keeps its
/// structure, so its perceptual hash too.
fn page(seed: u32, width: u32, height: u32) -> Vec<u8> {
    let image = image::GrayImage::from_fn(width, height, |column, row| {
        let cell = (column * 9 / width) * 8 + row * 8 / height;
        let mut mixed = cell ^ seed.wrapping_mul(0x9E37_79B9);
        mixed = mixed.wrapping_mul(0x85EB_CA6B);
        mixed ^= mixed >> 13;
        mixed = mixed.wrapping_mul(0xC2B2_AE35);
        mixed ^= mixed >> 16;
        image::Luma([u8::try_from(mixed % 256).unwrap()])
    });
    let mut png = Vec::new();
    image::DynamicImage::ImageLuma8(image)
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

/// A comic of `pages` pages drawn from `seeds`, at the given size.
fn write_comic(path: &Path, title: &str, seeds: &[u32], size: (u32, u32)) {
    let pages: Vec<(String, Vec<u8>)> = seeds
        .iter()
        .enumerate()
        .map(|(index, seed)| (format!("{index:03}.png"), page(*seed, size.0, size.1)))
        .collect();
    let info = format!("<ComicInfo><Title>{title}</Title></ComicInfo>");
    let mut entries: Vec<(&str, &[u8])> = pages
        .iter()
        .map(|(name, data)| (name.as_str(), data.as_slice()))
        .collect();
    entries.push(("ComicInfo.xml", info.as_bytes()));
    write_zip(path, &entries);
}

fn import_all(library: &mut Library, folder: &Path) -> Vec<BookId> {
    let options = ImportOptions {
        skip_duplicates: false,
        ..Default::default()
    };
    let report = library
        .import(&[folder.to_path_buf()], &options, &|_| {})
        .unwrap();
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    report.added
}

fn groups(library: &Library) -> Vec<DuplicateGroup> {
    library
        .find_duplicates(Limits::DEFAULT, &|_, _| {})
        .unwrap()
}

fn members(group: &DuplicateGroup) -> Vec<BookId> {
    let mut ids: Vec<BookId> = group.copies.iter().map(|copy| copy.book.id).collect();
    ids.sort_unstable();
    ids
}

/// Imported in name order: `a` the original, `b` the same text split
/// differently under another title and author, `c` 90 % of it, `d` another
/// text.
fn text_library(dir: &TempDir) -> (Library, Vec<BookId>) {
    let sources = dir.join("texts");
    fs::create_dir_all(&sources).unwrap();
    let text = words(1, 600);
    let (first, second) = text.split_at(250);
    write_text_epub(
        &sources.join("a.epub"),
        "Dune",
        "Frank Herbert",
        &[text.join(" ")],
    );
    write_text_epub(
        &sources.join("b.epub"),
        "Dune (omnibus scan)",
        "F. Herbert",
        &[first.join(" "), second.join(" ")],
    );
    let mut edited = text.clone();
    edited.truncate(560); // the last pages missing
    write_text_epub(
        &sources.join("c.epub"),
        "Dune, abridged",
        "Anon",
        &[edited.join(" ")],
    );
    write_text_epub(
        &sources.join("d.epub"),
        "Children of Dune",
        "Frank Herbert",
        &[words(2, 600).join(" ")],
    );
    let mut library = Library::create(&dir.join("library"), LibraryMode::Managed).unwrap();
    let ids = import_all(&mut library, &sources);
    (library, ids)
}

#[test]
fn test_same_text_is_found_whatever_the_chapters_and_metadata() {
    let dir = TempDir::new();
    let (library, ids) = text_library(&dir);
    let found = groups(&library);
    assert_eq!(found.len(), 1, "{found:#?}");
    let group = &found[0];
    assert_eq!(group.confidence, Confidence::SameContent);
    assert_eq!(members(group), ids[..3]);
    let similarity = group.similarity.unwrap();
    assert!(
        (0.5..1.0).contains(&similarity),
        "the abridged copy lowers it: {similarity}"
    );
}

#[test]
fn test_resized_scans_are_the_same_content() {
    let dir = TempDir::new();
    let sources = dir.join("comics");
    fs::create_dir_all(&sources).unwrap();
    let seeds: Vec<u32> = (0..12).collect();
    write_comic(&sources.join("a.cbz"), "Berserk 1", &seeds, (450, 600));
    write_comic(
        &sources.join("b.cbz"),
        "Berserk v01 (HQ)",
        &seeds,
        (900, 1200),
    );
    let mut extra = seeds.clone();
    extra.push(99); // one credits page more
    write_comic(
        &sources.join("c.cbz"),
        "berserk_01_scan",
        &extra,
        (300, 400),
    );
    let other: Vec<u32> = (40..52).collect();
    write_comic(&sources.join("d.cbz"), "Berserk 2", &other, (450, 600));
    let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();
    let ids = import_all(&mut library, &sources);

    let found = groups(&library);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].confidence, Confidence::SameContent);
    assert_eq!(members(&found[0]), ids[..3]);
    // The extra page moves the last page: cover and middle still match.
    assert!((found[0].similarity.unwrap() - 2.0 / 3.0).abs() < 1e-6);
}

#[test]
fn test_dismissed_content_pairs_are_not_linked() {
    let dir = TempDir::new();
    let (mut library, ids) = text_library(&dir);
    library.dismiss_duplicates(&ids[..3]).unwrap();
    assert!(groups(&library).is_empty());
}

#[test]
fn test_update_signatures_fills_in_books_imported_without_them() {
    let dir = TempDir::new();
    let (mut library, ids) = text_library(&dir);
    let database =
        rusqlite::Connection::open(library.root().join(".exlibrust/library.db")).unwrap();
    database.execute("DELETE FROM signatures", []).unwrap();
    assert!(
        groups(&library).is_empty(),
        "no signatures, no content links"
    );

    // A book whose file is gone is skipped, and tried again next time.
    let missing = library.book(ids[3]).unwrap().files[0].path.clone();
    let moved = dir.join("moved.epub");
    fs::rename(&missing, &moved).unwrap();
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let signed = library
        .update_signatures(Limits::DEFAULT, &|_, total| {
            assert_eq!(total, 3);
            calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        })
        .unwrap();
    assert_eq!(signed, 3);
    assert_eq!(calls.into_inner(), 4, "start, then one call per book");
    assert_eq!(members(&groups(&library)[0]), ids[..3]);

    fs::rename(&moved, &missing).unwrap();
    assert_eq!(
        library
            .update_signatures(Limits::DEFAULT, &|_, _| {})
            .unwrap(),
        1
    );
    assert_eq!(
        library
            .update_signatures(Limits::DEFAULT, &|_, _| {})
            .unwrap(),
        0
    );
}

#[test]
fn test_scan_duplicates_signs_older_books_before_grouping() {
    let dir = TempDir::new();
    let (mut library, ids) = text_library(&dir);
    let database =
        rusqlite::Connection::open(library.root().join(".exlibrust/library.db")).unwrap();
    database.execute("DELETE FROM signatures", []).unwrap();

    let stages = std::sync::Mutex::new(Vec::new());
    let found = library
        .scan_duplicates(Limits::DEFAULT, &|stage, _, total| {
            stages.lock().unwrap().push((stage, total));
        })
        .unwrap();
    assert_eq!(
        members(&found[0]),
        ids[..3],
        "content links need signatures"
    );
    let stages = stages.into_inner().unwrap();
    assert_eq!(stages.first(), Some(&(ScanStage::Signatures, 4)));
    let rating = stages
        .iter()
        .position(|(stage, _)| *stage == ScanStage::Rating)
        .unwrap();
    assert!(
        stages[..rating]
            .iter()
            .all(|(stage, _)| *stage == ScanStage::Signatures),
        "signatures first, then rating: {stages:?}"
    );
    assert!(
        stages[rating..]
            .iter()
            .all(|(stage, total)| *stage == ScanStage::Rating && *total == 3)
    );

    // Signed once: the next scan only rates.
    let again = std::sync::Mutex::new(Vec::new());
    library
        .scan_duplicates(Limits::DEFAULT, &|stage, _, total| {
            again.lock().unwrap().push((stage, total));
        })
        .unwrap();
    assert_eq!(again.into_inner().unwrap()[0], (ScanStage::Signatures, 0));
}
