//! Black-box tests of the public API of `exlibrust-core`.

use std::path::Path;

use exlibrust_core::{BookFormat, BookMetadata, Isbn, SearchQuery};

#[test]
fn test_scanned_file_to_search_query() {
    let format = BookFormat::from_path(Path::new("Dune - Frank Herbert.epub")).unwrap();
    assert_eq!(format, BookFormat::Epub);
    assert!(!format.is_comic());

    // An OPF identifier such as `<dc:identifier>urn:isbn:...</dc:identifier>`.
    let metadata = BookMetadata {
        title: Some("Dune".into()),
        isbn: Some(Isbn::parse("urn:isbn:978-0-441-01359-3").unwrap()),
        ..Default::default()
    };
    let query = SearchQuery::from_metadata(&metadata).unwrap();
    assert_eq!(query, SearchQuery::Isbn("0441013597".parse().unwrap()));
}

#[test]
fn test_unsupported_file_is_rejected() {
    let error = BookFormat::from_path(Path::new("notes.pdf")).unwrap_err();
    assert_eq!(error.to_string(), "unsupported format: notes.pdf");
}
