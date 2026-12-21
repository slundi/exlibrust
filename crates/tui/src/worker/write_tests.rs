//! Worker test: writing the library metadata into the EPUB file.

use std::{fs, io::Write, path::Path};

use exlibrust_core::{
    BookMetadata, BookRecord, EpubRecord, FieldSet, ImportOptions, Library, LibraryMode,
};
use ratatui_image::picker::Picker;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use super::{Message, Request, Response, Worker};

pub(super) const CONTAINER: &str = r#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
const PACKAGE: &str = r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="uid">urn:uuid:x</dc:identifier><dc:title>Old</dc:title><dc:language>en</dc:language></metadata><manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c"/></spine></package>"#;
pub(super) const CHAPTER: &str =
    r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><p>Hi</p></body></html>"#;

pub(super) fn write_zip(path: &Path, entries: &[(&str, &str)]) {
    let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
    for (name, content) in entries {
        let method = if *name == "mimetype" {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        zip.start_file(
            *name,
            SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

pub(super) async fn next(receiver: &mut UnboundedReceiver<Message>) -> Response {
    match receiver.recv().await.expect("worker channel open") {
        Message::Worker(response) => response,
        Message::Terminal(_) | Message::InputClosed => panic!("unexpected input"),
    }
}

#[tokio::test]
async fn test_write_metadata_updates_the_epub_or_explains_why_not() {
    let dir = std::env::temp_dir().join(format!("exlibrust-tui-write-{}", std::process::id()));
    if dir.exists() {
        fs::remove_dir_all(&dir).unwrap();
    }
    fs::create_dir_all(&dir).unwrap();
    let epub = dir.join("book.epub");
    write_zip(
        &epub,
        &[
            ("mimetype", "application/epub+zip"),
            ("META-INF/container.xml", CONTAINER),
            ("content.opf", PACKAGE),
            ("c.xhtml", CHAPTER),
        ],
    );
    let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();
    let report = library
        .import(
            std::slice::from_ref(&epub),
            &ImportOptions::default(),
            &|_| {},
        )
        .unwrap();
    let id = report.added[0];
    let edited = BookMetadata {
        title: Some("New".into()),
        authors: vec!["Ann".into()],
        language: Some("en".into()),
        ..BookMetadata::default()
    };
    library.set_metadata(id, &edited, FieldSet::TITLE).unwrap();
    let (sender, mut receiver) = unbounded_channel();
    let worker = Worker::new(
        library,
        ImportOptions::default(),
        Picker::halfblocks(),
        sender,
    );

    worker.dispatch(Request::WriteMetadata(id));
    let Response::MetadataWritten { id: written, path } = next(&mut receiver).await else {
        panic!("expected the write report");
    };
    assert_eq!((written, path.as_path()), (id, epub.as_path()));
    assert_eq!(EpubRecord::open(&epub).unwrap().metadata().unwrap(), edited);

    worker.dispatch(Request::WriteMetadata(exlibrust_core::BookId(99)));
    let Response::Failed(message) = next(&mut receiver).await else {
        panic!("expected a failure");
    };
    assert!(
        message.contains("cannot write the metadata") && message.contains("99"),
        "{message}"
    );
    drop(worker);
    fs::remove_dir_all(&dir).unwrap();
}
