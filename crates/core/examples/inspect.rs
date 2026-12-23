//! Inspects book files without a library: format, embedded metadata, cover,
//! then the table of contents of an EPUB or the pages of a comic.
//!
//! Run with: `cargo run -p exlibrust-core --example inspect -- book.epub manga.cbz`

use std::{path::Path, process::ExitCode};

use exlibrust_core::{AnyRecord, BookMetadata, BookRecord, ComicRecord, EpubRecord, Result, open};

/// ToC entries and page names printed at most.
const SHOWN: usize = 12;

fn main() -> ExitCode {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    if paths.is_empty() {
        eprintln!("usage: inspect <book>...");
        return ExitCode::FAILURE;
    }
    let mut status = ExitCode::SUCCESS;
    for path in &paths {
        if let Err(error) = inspect(Path::new(path)) {
            eprintln!("{path}: {error}");
            status = ExitCode::FAILURE;
        }
        println!();
    }
    status
}

fn inspect(path: &Path) -> Result<()> {
    let book = open(path)?;
    println!(
        "{} — {} ({:?})",
        path.display(),
        book.format(),
        book.media_kind()
    );
    print_metadata(&book.metadata()?);
    match book.cover()? {
        Some(cover) => println!(
            "  cover:     {} ({} bytes)",
            cover.media_type,
            cover.data.len()
        ),
        None => println!("  cover:     none"),
    }
    match &book {
        AnyRecord::Epub(epub) => print_contents(epub),
        AnyRecord::Comic(comic) => print_pages(comic),
        _ => {}
    }
    Ok(())
}

fn print_metadata(metadata: &BookMetadata) {
    let field = |label: &str, value: Option<String>| {
        if let Some(value) = value {
            println!("  {label:<10} {value}");
        }
    };
    field("title:", metadata.title.clone());
    field(
        "authors:",
        (!metadata.authors.is_empty()).then(|| metadata.authors.join(", ")),
    );
    field(
        "series:",
        metadata
            .series
            .as_ref()
            .map(|series| match metadata.series_index {
                Some(index) => format!("{series} #{index}"),
                None => series.clone(),
            }),
    );
    field("isbn:", metadata.isbn.as_ref().map(|isbn| isbn.to_string()));
    field("publisher:", metadata.publisher.clone());
    field("year:", metadata.year.map(|year| year.to_string()));
    field("language:", metadata.language.clone());
    field(
        "tags:",
        (!metadata.tags.is_empty()).then(|| metadata.tags.join(", ")),
    );
}

fn print_contents(epub: &EpubRecord) {
    let chapters = epub.chapters();
    let bytes: u64 = chapters.iter().map(|chapter| chapter.size).sum();
    println!(
        "  chapters:  {} ({} KiB of XHTML)",
        chapters.len(),
        bytes / 1024
    );
    let toc = epub.toc();
    if toc.is_empty() {
        return;
    }
    println!("  contents:");
    for entry in toc.iter().take(SHOWN) {
        println!("    {}{}", "  ".repeat(entry.depth), entry.label);
    }
    if toc.len() > SHOWN {
        println!("    … {} more", toc.len() - SHOWN);
    }
}

fn print_pages(comic: &ComicRecord) {
    println!(
        "  pages:     {} ({:?})",
        comic.page_count(),
        comic.reading_direction()
    );
    let names = comic.page_names();
    for name in names.iter().take(SHOWN) {
        println!("    {name}");
    }
    if names.len() > SHOWN {
        println!("    … {} more", names.len() - SHOWN);
    }
}
