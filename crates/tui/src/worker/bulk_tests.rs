//! Worker tests: bulk edit, rename preview and rename, metadata written
//! into many files, on a referenced library.

use std::{fs, io::Cursor, io::Write, path::Path};

use exlibrust_core::{
    BookId, BookRecord, BulkEdit, EpubRecord, ImportOptions, Library, LibraryMode, library::Edit,
};
use ratatui_image::picker::Picker;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use zip::{ZipWriter, write::SimpleFileOptions};

use super::{
    Message, Request, Response, Worker,
    write_tests::{CHAPTER, CONTAINER, next, write_zip},
};

fn write_epub(path: &Path, title: &str) {
    let package = format!(
        r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="uid">urn:uuid:{title}</dc:identifier><dc:title>{title}</dc:title><dc:language>en</dc:language></metadata><manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c"/></spine></package>"#
    );
    write_zip(
        path,
        &[
            ("mimetype", "application/epub+zip"),
            ("META-INF/container.xml", CONTAINER),
            ("content.opf", &package),
            ("c.xhtml", CHAPTER),
        ],
    );
}

fn write_comic(path: &Path) {
    let mut png = Vec::new();
    image::DynamicImage::new_luma8(4, 6)
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
    zip.start_file("001.png", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(&png).unwrap();
    zip.start_file("ComicInfo.xml", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"<ComicInfo><Title>Comic</Title></ComicInfo>")
        .unwrap();
    zip.finish().unwrap();
}

/// Responses until the first one that is not progress, with the progress.
async fn finished(receiver: &mut UnboundedReceiver<Message>) -> (Vec<(usize, usize)>, Response) {
    let mut progress = Vec::new();
    loop {
        match next(receiver).await {
            Response::WriteProgress { done, total } => progress.push((done, total)),
            other => return (progress, other),
        }
    }
}

#[tokio::test]
async fn test_bulk_edit_rename_and_write_many_on_a_referenced_library() {
    let dir = std::env::temp_dir().join(format!("exlibrust-tui-bulk-{}", std::process::id()));
    if dir.exists() {
        fs::remove_dir_all(&dir).unwrap();
    }
    let sources = dir.join("sources");
    fs::create_dir_all(&sources).unwrap();
    write_epub(&sources.join("a.epub"), "Alpha");
    write_epub(&sources.join("b.epub"), "Beta");
    write_comic(&sources.join("c.cbz"));
    let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();
    let report = library
        .import(
            std::slice::from_ref(&sources),
            &ImportOptions::default(),
            &|_| {},
        )
        .unwrap();
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    let mut ids = report.added;
    ids.sort_unstable();
    assert_eq!(ids.len(), 3);
    let (sender, mut receiver) = unbounded_channel();
    let worker = Worker::new(
        library,
        ImportOptions::default(),
        Picker::halfblocks(),
        sender,
    );

    worker.dispatch(Request::MarkedBooks(vec![ids[2], ids[0]]));
    let Response::MarkedBooks(books) = next(&mut receiver).await else {
        panic!("expected the marked books");
    };
    let loaded: Vec<BookId> = books.iter().map(|book| book.id).collect();
    assert_eq!(loaded, [ids[2], ids[0]], "in the requested order");

    let edit = BulkEdit {
        authors: Edit::Set(vec!["Ann Writer".into()]),
        ..BulkEdit::default()
    };
    worker.dispatch(Request::BulkEdit {
        ids: ids.clone(),
        edit: Box::new(edit),
    });
    let Response::BulkEdited {
        changed, renamed, ..
    } = next(&mut receiver).await
    else {
        panic!("expected the bulk edit report");
    };
    assert_eq!((changed.len(), renamed), (3, 0), "referenced files stay");

    worker.dispatch(Request::PlanRenames {
        ids: ids.clone(),
        folder: None,
    });
    let Response::RenamePlan(plan) = next(&mut receiver).await else {
        panic!("expected a rename plan");
    };
    assert!(plan.renames.is_empty() && plan.folder.is_none());
    assert_eq!(plan.referenced, 3);
    assert!(plan.pattern.contains("<title>"), "{}", plan.pattern);

    let sorted = dir.join("sorted");
    worker.dispatch(Request::PlanRenames {
        ids: ids.clone(),
        folder: Some(sorted.clone()),
    });
    let Response::RenamePlan(plan) = next(&mut receiver).await else {
        panic!("expected a rename plan");
    };
    assert_eq!(plan.renames.len(), 3);
    assert!(
        plan.renames
            .iter()
            .all(|rename| rename.to.starts_with(&sorted))
    );
    assert!(sources.join("a.epub").exists(), "a dry run");

    worker.dispatch(Request::Rename {
        ids: ids.clone(),
        folder: Some(sorted.clone()),
    });
    let Response::Renamed(renames) = next(&mut receiver).await else {
        panic!("expected the renames");
    };
    assert_eq!(renames, plan.renames);
    assert!(renames.iter().all(|rename| rename.to.is_file()));
    assert!(!sources.join("a.epub").exists());

    // One EPUB written, the comic skipped, the vanished EPUB failed.
    let epubs: Vec<&Path> = renames
        .iter()
        .map(|rename| rename.to.as_path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "epub")
        })
        .collect();
    fs::remove_file(epubs[1]).unwrap();
    worker.dispatch(Request::WriteMetadataMany(ids.clone()));
    let (progress, response) = finished(&mut receiver).await;
    assert_eq!(progress, [(1, 3), (2, 3), (3, 3)]);
    let Response::MetadataWrittenMany {
        ids: written_ids,
        written,
        skipped,
        failed,
    } = response
    else {
        panic!("expected the write report");
    };
    assert_eq!(written_ids, ids);
    assert_eq!((written, skipped, failed), (1, 1, 1));
    let metadata = EpubRecord::open(epubs[0]).unwrap().metadata().unwrap();
    assert_eq!(metadata.authors, ["Ann Writer"]);

    worker.dispatch(Request::MarkedBooks(vec![BookId(999)]));
    assert!(matches!(next(&mut receiver).await, Response::Failed(_)));
    drop(worker);
    fs::remove_dir_all(&dir).unwrap();
}
