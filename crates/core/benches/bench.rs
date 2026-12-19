//! Criterion benchmarks of `exlibrust-core` hot paths.

#[path = "../tests/common/mod.rs"]
mod common;

use std::{hint::black_box, path::Path};

use common::{TempDir, image, write_cb7, write_cbr, write_full_epub3, write_zip};
use criterion::{Criterion, criterion_group, criterion_main};
use exlibrust_core::{BookFormat, BookRecord, Isbn, natural_cmp, open};

const COMIC_INFO: &[u8] =
    b"<ComicInfo><Series>Bench</Series><Number>1</Number><Writer>Someone</Writer></ComicInfo>";

fn bench_isbn_parse(criterion: &mut Criterion) {
    criterion.bench_function("isbn_parse_isbn10_with_prefix", |bencher| {
        bencher.iter(|| Isbn::parse(black_box("ISBN-10: 0-306-40615-2")));
    });
    criterion.bench_function("isbn_parse_isbn13", |bencher| {
        bencher.iter(|| Isbn::parse(black_box("9780306406157")));
    });
}

fn bench_format_detection(criterion: &mut Criterion) {
    criterion.bench_function("format_from_path", |bencher| {
        bencher.iter(|| BookFormat::from_path(black_box(Path::new("/library/Berserk 01.CBZ"))));
    });
}

fn bench_natural_sort(criterion: &mut Criterion) {
    let names: Vec<String> = (0..200)
        .rev()
        .map(|page| format!("chapter/page{page}.jpg"))
        .collect();
    criterion.bench_function("natural_sort_200_pages", |bencher| {
        bencher.iter(|| {
            let mut sorted = names.clone();
            sorted.sort_by(|left, right| natural_cmp(left, right));
            sorted
        });
    });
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
    entries.push(("ComicInfo.xml", COMIC_INFO));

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
    for (label, path) in books {
        criterion.bench_function(&format!("scan_{label}_metadata_and_cover"), |bencher| {
            bencher.iter(|| {
                let record = open(black_box(&path)).unwrap();
                (record.metadata().unwrap(), record.cover().unwrap())
            });
        });
    }
}

criterion_group!(
    benches,
    bench_isbn_parse,
    bench_format_detection,
    bench_natural_sort,
    bench_scan
);
criterion_main!(benches);
