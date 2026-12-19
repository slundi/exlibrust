//! Prints the format, metadata and cover size of each book given on the
//! command line; arguments that are ISBNs are normalised instead.
//!
//! Run with: `cargo run -p exlibrust-core --example basic -- book.epub manga.cbz 0-306-40615-2`

use std::path::Path;

use exlibrust_core::{BookRecord, Isbn, open};

fn main() {
    for argument in std::env::args().skip(1) {
        if let Ok(isbn) = Isbn::parse(&argument) {
            println!("{argument}: ISBN-13 {isbn}");
            continue;
        }
        let book = match open(Path::new(&argument)) {
            Ok(book) => book,
            Err(error) => {
                println!("{argument}: {error}");
                continue;
            }
        };
        println!("{argument}: {} ({:?})", book.format(), book.media_kind());
        match book.metadata() {
            Ok(metadata) => println!("  {metadata:#?}"),
            Err(error) => println!("  metadata: {error}"),
        }
        match book.cover() {
            Ok(Some(cover)) => {
                println!("  cover: {} ({} bytes)", cover.media_type, cover.data.len())
            }
            Ok(None) => println!("  cover: none"),
            Err(error) => println!("  cover: {error}"),
        }
    }
}
