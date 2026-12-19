//! Criterion benchmarks of `exlibrust-core` hot paths.

use std::{hint::black_box, path::Path};

use criterion::{Criterion, criterion_group, criterion_main};
use exlibrust_core::{BookFormat, Isbn};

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

criterion_group!(benches, bench_isbn_parse, bench_format_detection);
criterion_main!(benches);
