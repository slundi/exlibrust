# exlibrust-core

[![crates.io](https://img.shields.io/crates/v/exlibrust-core.svg)](https://crates.io/crates/exlibrust-core)
[![docs.rs](https://docs.rs/exlibrust-core/badge.svg)](https://docs.rs/exlibrust-core)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

The library behind [exlibrust](https://codeberg.org/slundi/exlibrust), a small, fast e-book and
manga library manager. It has no user interface code: the `exlibrust` terminal application, and
later a desktop one, are thin front-ends over it.

- **Formats**: EPUB 2 / 3 (metadata, cover, chapters, table of contents, full-text search, chapter
  XHTML parsed into a neutral `Document` model), CBZ, CBR and CB7 comics (pages in natural order,
  `ComicInfo.xml`, reading direction). Files are untrusted input: archive entry counts and sizes
  are bounded by `Limits`.
- **Library**: an SQLite catalogue (managed or referenced files), parallel import with duplicate
  detection, full-text search, metadata edits with locked fields, renaming by pattern, reading
  progress and bookmarks, duplicate finding with content signatures and merging, metadata written
  back into EPUB files.
- **Online metadata**: OpenLibrary, Google Books, Comic Vine, AniList, MangaDex and Jikan behind
  one HTTP client (rate limits, retries, on-disk cache); candidates scored against a book and
  applied when the match is certain.
- **E-readers**: detection of mounted Kobo, Kindle, PocketBook and Boox readers, image
  optimisation for e-ink (greyscale, resize, dithering), image removal, free-space check.

## Example

```rust,no_run
use exlibrust_core::{BookQuery, ImportOptions, Library, LibraryMode};

let mut library = Library::open_or_create("Books".as_ref(), LibraryMode::Managed)?;
let report = library.import(&["Downloads".into()], &ImportOptions::default(), &|_| {})?;
println!("{} books added", report.added.len());

let query = BookQuery { search: Some("dune herbert".into()), ..BookQuery::default() };
for book in library.books(&query)? {
    println!("{:?} by {}", book.title, book.authors.join(", "));
}
# Ok::<(), exlibrust_core::Error>(())
```

More in [`examples/`](https://codeberg.org/slundi/exlibrust/src/branch/master/crates/core/examples):
`inspect` (a file's metadata, contents and pages), `catalogue` (import and search) and `lookup`
(online metadata for a file).

## Cargo features

- `cbr` (default): CBR support through the `unrar` crate, which bundles the UnRAR C++ source under
  the freeware unRAR licence and needs a C++ compiler. Disable default features to leave it out.
- `serde`: `Serialize` / `Deserialize` on the data types (books, metadata, candidates, duplicate
  groups, devices, reading positions, chapter documents…), enums written as `snake_case` slugs,
  ISBNs as their 13 digits, field sets as lists of field names. No extra dependency.

The online providers need a [tokio](https://tokio.rs) runtime.

## Minimum supported Rust version

Rust 1.93.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-Apache-2.0) or [MIT license](LICENSE-MIT) at your option.
