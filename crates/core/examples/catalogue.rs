//! A minimal catalogue: opens (or creates) a library, imports files and
//! folders into it, then lists its books by series, or the books matching a
//! full-text search.
//!
//! Run with:
//!
//! ```text
//! cargo run -p exlibrust-core --example catalogue -- ~/Books ~/Downloads/books
//! cargo run -p exlibrust-core --example catalogue -- ~/Books --search "dune herbert"
//! ```
//!
//! The library is created in referenced mode: files stay where they are.

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

use exlibrust_core::{
    BookQuery, BookSummary, ImportOptions, ImportProgress, ImportStage, Library, LibraryMode,
    Result, SortKey,
};

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let Some(root) = arguments.next() else {
        eprintln!("usage: catalogue <library> [<file or folder>...] [--search <words>]");
        return ExitCode::FAILURE;
    };
    let mut inputs = Vec::new();
    let mut search = None;
    while let Some(argument) = arguments.next() {
        if argument == "--search" {
            search = arguments.next();
        } else {
            inputs.push(PathBuf::from(argument));
        }
    }
    match run(Path::new(&root), &inputs, search) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(root: &Path, inputs: &[PathBuf], search: Option<String>) -> Result<()> {
    let mut library = Library::open_or_create(root, LibraryMode::Referenced)?;
    if !inputs.is_empty() {
        import(&mut library, inputs)?;
    }
    let query = BookQuery {
        search,
        sort: SortKey::Series,
        descending: false,
    };
    let books = library.books(&query)?;
    println!("{} of {} books", books.len(), library.count()?);
    for book in &books {
        println!("{}", line(book));
    }
    Ok(())
}

fn import(library: &mut Library, inputs: &[PathBuf]) -> Result<()> {
    // Called from the reading threads: report on stderr, keep stdout clean.
    let progress = |progress: ImportProgress| {
        let stage = match progress.stage {
            ImportStage::Scanning => return,
            ImportStage::Reading => "reading",
            ImportStage::Saving => "saving",
        };
        if progress.done == progress.total {
            eprintln!("{stage}: {} files", progress.total);
        }
    };
    let report = library.import(inputs, &ImportOptions::default(), &progress)?;
    println!(
        "imported {} books, skipped {} duplicates, {} failures",
        report.added.len(),
        report.duplicates.len(),
        report.failures.len()
    );
    for duplicate in &report.duplicates {
        println!(
            "  duplicate of book {} ({:?}): {}",
            duplicate.existing,
            duplicate.reason,
            duplicate.path.display()
        );
    }
    for failure in &report.failures {
        println!("  failed: {}: {}", failure.path.display(), failure.error);
    }
    Ok(())
}

fn line(book: &BookSummary) -> String {
    let series = match (&book.series, book.series_index) {
        (Some(series), Some(index)) => format!("{series} #{index} — "),
        (Some(series), None) => format!("{series} — "),
        _ => String::new(),
    };
    let format = book
        .format
        .map_or_else(|| "?".to_owned(), |format| format.to_string());
    format!(
        "{:>5}  {series}{} by {} [{format}]{}",
        book.id,
        book.title.as_deref().unwrap_or("(untitled)"),
        if book.authors.is_empty() {
            "unknown".to_owned()
        } else {
            book.authors.join(", ")
        },
        if book.missing { " (missing)" } else { "" }
    )
}
