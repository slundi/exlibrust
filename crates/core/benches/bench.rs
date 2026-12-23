//! Criterion benchmarks of what users wait for: scanning and importing
//! books, listing and searching a large library, opening a long chapter,
//! finding duplicates, preparing a comic for an e-reader and ranking online
//! candidates. Every fixture is generated in code.

#[path = "../tests/common/mod.rs"]
mod common;

use std::{fs, hint::black_box, path::Path};

use common::{
    TempDir, gradient_png, image, opf, write_cb7, write_cbr, write_epub, write_full_epub3,
    write_simple_epub, write_zip,
};
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use exlibrust_core::{
    BookMetadata, BookQuery, BookRecord, Candidate, Device, DeviceProfile, EpubRecord,
    ImportOptions, Library, LibraryMode, Limits, MediaKind, SendOptions, SortKey,
    matching::{MatchTarget, rank},
    open,
};

const ADJECTIVES: [&str; 10] = [
    "Silent", "Crimson", "Hidden", "Last", "Broken", "Golden", "Distant", "Burning", "Frozen",
    "Lost",
];
const NOUNS: [&str; 10] = [
    "Empire", "Garden", "River", "Station", "Archive", "Kingdom", "Harbour", "Forest", "Machine",
    "Tower",
];
const AUTHORS: [&str; 8] = [
    "Ursula Vance",
    "Isaac Morrow",
    "Octavia Lane",
    "Frank Holt",
    "Mary Shelton",
    "Jules Verran",
    "Ann Leckford",
    "Terry Pratley",
];

/// Title and author of the `index`-th generated book: 100 distinct titles,
/// numbered beyond that ("The Silent Empire 3").
fn book_identity(index: usize) -> (String, &'static str) {
    let base = format!(
        "The {} {}",
        ADJECTIVES[index % ADJECTIVES.len()],
        NOUNS[(index / ADJECTIVES.len()) % NOUNS.len()]
    );
    let title = match index / 100 {
        0 => base,
        volume => format!("{base} {volume}"),
    };
    (title, AUTHORS[index % AUTHORS.len()])
}

/// Writes `count` EPUBs with a real cover into `folder`.
fn write_epubs(folder: &Path, count: usize) {
    fs::create_dir_all(folder).unwrap();
    for index in 0..count {
        let (title, author) = book_identity(index);
        write_simple_epub(
            &folder.join(format!("{index:04}.epub")),
            &title,
            author,
            None,
        );
    }
}

/// Writes `count` CBZ comics of 20 pages (a real first page, for the
/// thumbnail) with a `ComicInfo.xml` into `folder`.
fn write_comics(folder: &Path, count: usize) {
    fs::create_dir_all(folder).unwrap();
    let cover = gradient_png(300, 450);
    let pages: Vec<(String, Vec<u8>)> = (2..=20)
        .map(|page| (format!("{page:03}.png"), image(&format!("page {page}"))))
        .collect();
    for index in 0..count {
        let info = format!(
            "<ComicInfo><Series>Saga {}</Series><Number>{}</Number><Writer>Artist {}</Writer></ComicInfo>",
            index / 10,
            index % 10 + 1,
            index % 7
        );
        let mut entries: Vec<(&str, &[u8])> = vec![("001.png", &cover)];
        entries.extend(
            pages
                .iter()
                .map(|(name, data)| (name.as_str(), data.as_slice())),
        );
        entries.push(("ComicInfo.xml", info.as_bytes()));
        write_zip(&folder.join(format!("comic {index:03}.cbz")), &entries);
    }
}

/// A referenced library holding every book of `sources`.
fn library_of(dir: &TempDir, sources: &Path, skip_duplicates: bool) -> Library {
    let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();
    let options = ImportOptions {
        skip_duplicates,
        ..ImportOptions::default()
    };
    library
        .import(&[sources.to_path_buf()], &options, &|_| {})
        .unwrap();
    library
}

/// Opening a book, reading its metadata and cover: what a library scan does.
fn bench_scan(criterion: &mut Criterion) {
    let dir = TempDir::new();
    let pages: Vec<(String, Vec<u8>)> = (1..=100)
        .map(|page| (format!("{page:03}.jpg"), image(&"x".repeat(page * 100))))
        .collect();
    let mut entries: Vec<(&str, &[u8])> = pages
        .iter()
        .map(|(name, data)| (name.as_str(), data.as_slice()))
        .collect();
    let info =
        b"<ComicInfo><Series>Bench</Series><Number>1</Number><Writer>Someone</Writer></ComicInfo>";
    entries.push(("ComicInfo.xml", info));

    let epub = dir.join("book.epub");
    write_full_epub3(&epub);
    let cbz = dir.join("book.cbz");
    write_zip(&cbz, &entries);
    let cb7 = dir.join("book.cb7");
    write_cb7(&cb7, &entries);
    let cbr = dir.join("book.cbr");
    write_cbr(&cbr, &entries);

    let mut books = vec![("epub", epub), ("cbz", cbz), ("cb7", cb7)];
    if cfg!(feature = "cbr") {
        books.push(("cbr", cbr));
    }
    let mut group = criterion.benchmark_group("scan");
    for (label, path) in books {
        group.bench_function(format!("{label}_metadata_and_cover"), |bencher| {
            bencher.iter(|| {
                let record = open(black_box(&path)).unwrap();
                (record.metadata().unwrap(), record.cover().unwrap())
            });
        });
    }
    group.finish();
}

/// Importing a folder of 60 EPUBs and 40 comics into a new managed library:
/// hashing, metadata, cover thumbnails, content signatures, copies.
fn bench_import(criterion: &mut Criterion) {
    let dir = TempDir::new();
    let sources = dir.join("sources");
    write_epubs(&sources.join("books"), 60);
    write_comics(&sources.join("comics"), 40);

    let mut group = criterion.benchmark_group("import");
    group.sample_size(10);
    group.bench_function("100_books_managed", |bencher| {
        bencher.iter_batched(
            TempDir::new,
            |target| {
                let mut library =
                    Library::create(&target.join("library"), LibraryMode::Managed).unwrap();
                let report = library
                    .import(
                        std::slice::from_ref(&sources),
                        &ImportOptions::default(),
                        &|_| {},
                    )
                    .unwrap();
                assert_eq!(report.added.len(), 100);
                // Removing the copies is left out of the measure.
                (target, library)
            },
            BatchSize::PerIteration,
        );
    });
    group.finish();
}

/// Browsing a library of 1,000 books: the sorted listing and full-text
/// searches the library screen runs on every keystroke.
fn bench_library(criterion: &mut Criterion) {
    let dir = TempDir::new();
    let sources = dir.join("sources");
    write_epubs(&sources, 1000);
    let library = library_of(&dir, &sources, false);
    assert_eq!(library.count().unwrap(), 1000);

    let mut group = criterion.benchmark_group("library_1000_books");
    for (label, sort) in [
        ("list_by_title", SortKey::Title),
        ("list_by_author", SortKey::Author),
    ] {
        let query = BookQuery {
            sort,
            ..BookQuery::default()
        };
        group.bench_function(label, |bencher| {
            bencher.iter(|| library.books(black_box(&query)).unwrap());
        });
    }
    for (label, words) in [
        ("search_one_word", "garden"),
        ("search_prefixes", "silent emp"),
        ("search_author_and_title", "vance crimson"),
    ] {
        let query = BookQuery {
            search: Some(words.to_owned()),
            ..BookQuery::default()
        };
        group.bench_function(label, |bencher| {
            bencher.iter(|| library.books(black_box(&query)).unwrap());
        });
    }
    let id = library.books(&BookQuery::default()).unwrap()[500].id;
    group.bench_function("book_details", |bencher| {
        bencher.iter(|| library.book(black_box(id)).unwrap());
    });
    group.finish();
}

/// A chapter of about 25,000 words with styled text, links, headings and a
/// table, as found in novels and textbooks.
fn long_chapter(number: usize) -> String {
    let mut body = format!("<h1 id=\"c{number}\">Chapter {number}</h1>\n");
    for paragraph in 0..400 {
        if paragraph % 50 == 0 {
            body.push_str(&format!(
                "<h2 id=\"s{paragraph}\">Section {paragraph}</h2>\n"
            ));
        }
        body.push_str(&format!(
            "<p class=\"text\">It was the <em>{}</em> hour when the <strong>{}</strong> \
             opened its doors&nbsp;; nobody in the café had seen it coming. \
             See <a href=\"#s0\">the first section</a> or the \
             <a href=\"https://example.org/notes\">notes</a>. \
             The lamps of the harbour burned low while the river carried \
             the last boats out to sea, and the travellers waited.</p>\n",
            ADJECTIVES[paragraph % ADJECTIVES.len()],
            NOUNS[paragraph % NOUNS.len()]
        ));
    }
    body.push_str("<table><tr><th>Year</th><th>Event</th></tr>");
    for row in 0..20 {
        body.push_str(&format!(
            "<tr><td>{}</td><td>Event {row}</td></tr>",
            1900 + row
        ));
    }
    body.push_str("</table>");
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n\
         <html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>{number}</title></head>\
         <body>{body}</body></html>"
    )
}

/// Opening a chapter in the reader and searching the whole book.
fn bench_reading(criterion: &mut Criterion) {
    let dir = TempDir::new();
    let path = dir.join("novel.epub");
    let chapters: Vec<(String, String)> = (1..=20)
        .map(|number| (format!("text/c{number:02}.xhtml"), long_chapter(number)))
        .collect();
    let manifest: String = (1..=20)
        .map(|number| {
            format!(
                r#"<item id="c{number}" href="text/c{number:02}.xhtml" media-type="application/xhtml+xml"/>"#
            )
        })
        .collect();
    let spine: String = (1..=20)
        .map(|number| format!(r#"<itemref idref="c{number}"/>"#))
        .collect();
    let package = opf(
        "3.0",
        r#"<dc:identifier id="uid">urn:uuid:novel</dc:identifier><dc:title>Novel</dc:title><dc:language>en</dc:language>"#,
        &manifest,
    )
    .replace(r#"<itemref idref="chapter"/>"#, &spine);
    let files: Vec<(&str, &[u8])> = chapters
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_bytes()))
        .collect();
    write_epub(&path, &package, &files);
    let epub = EpubRecord::open(&path).unwrap();
    assert_eq!(epub.chapters().len(), 20);

    let mut group = criterion.benchmark_group("epub_reader");
    group.bench_function("open_book_and_toc", |bencher| {
        bencher.iter(|| {
            let record = EpubRecord::open(black_box(&path)).unwrap();
            (record.chapters(), record.toc())
        });
    });
    group.bench_function("read_chapter_25k_words", |bencher| {
        bencher.iter(|| epub.read_chapter(black_box(1)).unwrap());
    });
    let document = epub.read_chapter(1).unwrap();
    group.bench_function("find_in_chapter", |bencher| {
        bencher.iter(|| document.find(black_box("harbour")));
    });
    group.sample_size(10);
    group.bench_function("search_book_500k_words", |bencher| {
        bencher.iter(|| epub.search(black_box("travellers waited"), 100).unwrap());
    });
    group.finish();
}

/// A valid ISBN-13 (`978` prefix) numbered `serial`.
fn isbn13(serial: usize) -> String {
    let digits = format!("978{serial:09}");
    let sum: u32 = digits
        .chars()
        .filter_map(|digit| digit.to_digit(10))
        .zip([1, 3].into_iter().cycle())
        .map(|(digit, weight)| digit * weight)
        .sum();
    format!("{digits}{}", (10 - sum % 10) % 10)
}

/// Looking for duplicates among 300 books, 60 of them other editions of
/// others (same title and author, an ISBN, different files), signatures
/// computed first.
fn bench_duplicates(criterion: &mut Criterion) {
    let dir = TempDir::new();
    let sources = dir.join("sources");
    write_epubs(&sources.join("originals"), 240);
    let copies = sources.join("copies");
    fs::create_dir_all(&copies).unwrap();
    for index in (0..240).step_by(4) {
        let (title, author) = book_identity(index);
        write_simple_epub(
            &copies.join(format!("{index:04} copy.epub")),
            &title,
            author,
            Some(&isbn13(index)),
        );
    }
    let mut library = library_of(&dir, &sources, false);
    assert_eq!(library.count().unwrap(), 300);
    library
        .update_signatures(Limits::DEFAULT, &|_, _| {})
        .unwrap();
    let groups = library
        .find_duplicates(Limits::DEFAULT, &|_, _| {})
        .unwrap();
    assert!(groups.len() >= 60, "{} groups", groups.len());

    let mut group = criterion.benchmark_group("duplicates");
    group.sample_size(10);
    group.bench_function("find_among_300_books", |bencher| {
        bencher.iter(|| {
            library
                .find_duplicates(Limits::DEFAULT, &|_, _| {})
                .unwrap()
        });
    });
    group.finish();
}

/// Preparing a scanned comic for a Kobo (resize, grey, dither, JPEG) and
/// copying it: the slow part of sending to an e-reader.
fn bench_send(criterion: &mut Criterion) {
    let dir = TempDir::new();
    let sources = dir.join("sources");
    fs::create_dir_all(&sources).unwrap();
    let pages: Vec<(String, Vec<u8>)> = (1..=8)
        .map(|page| (format!("p{page:02}.png"), gradient_png(1400, 2000)))
        .collect();
    let mut entries: Vec<(&str, &[u8])> = pages
        .iter()
        .map(|(name, data)| (name.as_str(), data.as_slice()))
        .collect();
    let info =
        b"<ComicInfo><Series>Scans</Series><Number>1</Number><Writer>Someone</Writer></ComicInfo>";
    entries.push(("ComicInfo.xml", info));
    write_cb7(&sources.join("scans.cb7"), &entries);
    let library = library_of(&dir, &sources, true);
    let id = library.books(&BookQuery::default()).unwrap()[0].id;
    let kobo = Device::new(
        dir.join("KOBOeReader"),
        DeviceProfile::preset("kobo").unwrap(),
    );
    fs::create_dir_all(&kobo.root).unwrap();
    let options = SendOptions {
        force: true,
        ..SendOptions::default()
    };

    let mut group = criterion.benchmark_group("send_to_kobo");
    group.sample_size(10);
    group.bench_function("estimate_8_page_comic", |bencher| {
        bencher.iter(|| {
            library
                .estimate_send(id, &kobo, &options, Limits::DEFAULT)
                .unwrap()
        });
    });
    group.bench_function("send_8_page_comic", |bencher| {
        bencher.iter(|| {
            library
                .send_to_device(id, &kobo, &options, Limits::DEFAULT, &|_| {})
                .unwrap()
        });
    });
    group.finish();
}

/// Ranking the answers of the providers for a manga volume, as the
/// candidate picker does.
fn bench_matching(criterion: &mut Criterion) {
    let target = MatchTarget::new(
        BookMetadata {
            title: Some("Berserk".to_owned()),
            authors: vec!["Kentaro Miura".to_owned()],
            ..BookMetadata::default()
        },
        MediaKind::Manga,
        Some("Berserk v07.cbz"),
    );
    let candidates: Vec<Candidate> = (0..50)
        .map(|index| Candidate {
            provider: ["anilist", "mangadex", "jikan", "openlibrary"][index % 4],
            provider_id: index.to_string(),
            metadata: BookMetadata {
                title: Some(match index % 5 {
                    0 => "Berserk".to_owned(),
                    1 => format!("Berserk, Vol. {}", index % 40 + 1),
                    2 => "Berserk: The Prototype".to_owned(),
                    3 => format!("The {} {}", ADJECTIVES[index % 10], NOUNS[index % 10]),
                    _ => "Berserk Deluxe Edition".to_owned(),
                }),
                authors: vec![if index % 3 == 0 {
                    "Miura, Kentaro".to_owned()
                } else {
                    AUTHORS[index % AUTHORS.len()].to_owned()
                }],
                year: Some(1989 + i32::try_from(index).unwrap()),
                ..BookMetadata::default()
            },
            cover_url: None,
        })
        .collect();

    criterion.bench_function("matching/rank_50_candidates", |bencher| {
        bencher.iter_batched(
            || candidates.clone(),
            |candidates| rank(black_box(&target), candidates),
            BatchSize::SmallInput,
        );
    });
}

criterion_group!(
    benches,
    bench_scan,
    bench_import,
    bench_library,
    bench_reading,
    bench_duplicates,
    bench_send,
    bench_matching
);
criterion_main!(benches);
