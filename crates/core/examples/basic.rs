//! Detects the format of the given files and normalises ISBNs.
//!
//! Run with: `cargo run -p exlibrust-core --example basic -- book.epub 0-306-40615-2`

use std::path::Path;

use exlibrust_core::{BookFormat, Isbn};

fn main() {
    for argument in std::env::args().skip(1) {
        if let Ok(isbn) = Isbn::parse(&argument) {
            println!("{argument}: ISBN-13 {isbn}");
            continue;
        }
        match BookFormat::from_path(Path::new(&argument)) {
            Ok(format) => println!("{argument}: {format} ({})", format.mime_type()),
            Err(error) => println!("{argument}: {error}"),
        }
    }
}
