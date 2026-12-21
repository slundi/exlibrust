//! Worker test: duplicate scan on its own connection, merge and dismissal.

use std::{fs, path::Path};

use exlibrust_core::{
    BookQuery, Confidence, ImportOptions, Library, LibraryMode, MergeOthers, RemoveFiles,
};
use ratatui_image::picker::Picker;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use super::{
    Message, Request, Response, ScanStage, Worker,
    write_tests::{CHAPTER, CONTAINER, next, write_zip},
};

/// An EPUB of `title` by Ann Writer; `copy` changes the identifier, so the
/// bytes differ but the metadata does not.
fn write_copy(path: &Path, title: &str, copy: &str) {
    let package = format!(
        r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="uid">urn:uuid:{title}-{copy}</dc:identifier><dc:title>{title}</dc:title><dc:creator>Ann Writer</dc:creator><dc:language>en</dc:language></metadata><manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c"/></spine></package>"#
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

/// The answer to a scan, with the stages its progress went through.
async fn scanned(receiver: &mut UnboundedReceiver<Message>) -> (Vec<ScanStage>, Response) {
    let mut stages = Vec::new();
    loop {
        match next(receiver).await {
            Response::ScanProgress { stage, .. } => {
                if stages.last() != Some(&stage) {
                    stages.push(stage);
                }
            }
            other => return (stages, other),
        }
    }
}

#[tokio::test]
async fn test_scan_merge_and_dismiss() {
    let dir = std::env::temp_dir().join(format!("exlibrust-tui-dupes-{}", std::process::id()));
    if dir.exists() {
        fs::remove_dir_all(&dir).unwrap();
    }
    for folder in ["one", "two"] {
        let sources = dir.join("sources").join(folder);
        fs::create_dir_all(&sources).unwrap();
        write_copy(&sources.join("alpha.epub"), "Alpha", folder);
        write_copy(&sources.join("beta.epub"), "Beta", folder);
    }
    let mut library = Library::create(&dir.join("library"), LibraryMode::Managed).unwrap();
    let options = ImportOptions {
        skip_duplicates: false,
        ..ImportOptions::default()
    };
    let report = library
        .import(&[dir.join("sources")], &options, &|_| {})
        .unwrap();
    assert_eq!(report.added.len(), 4);
    let (sender, mut receiver) = unbounded_channel();
    let worker = Worker::new(library, options, Picker::halfblocks(), sender);

    worker.dispatch(Request::FindDuplicates);
    let (stages, response) = scanned(&mut receiver).await;
    assert_eq!(stages, [ScanStage::Signatures, ScanStage::Rating]);
    let Response::Duplicates(groups) = response else {
        panic!("expected the groups");
    };
    assert_eq!(groups.len(), 2);
    assert!(
        groups
            .iter()
            .all(|group| group.confidence == Confidence::SameMetadata)
    );
    let ids = |index: usize| -> Vec<_> {
        groups[index]
            .copies
            .iter()
            .map(|copy| copy.book.id)
            .collect()
    };
    let (first, second) = (ids(0), ids(1));

    worker.dispatch(Request::PlanMerge {
        keep: first[0],
        others: first[1..].to_vec(),
    });
    let Response::MergePlan(plan) = next(&mut receiver).await else {
        panic!("expected a merge plan");
    };
    assert_eq!(
        (plan.keep, plan.removed.as_slice()),
        (first[0], &first[1..])
    );

    worker.dispatch(Request::Merge {
        keep: first[0],
        others: first[1..].to_vec(),
        action: MergeOthers::Remove(RemoveFiles::Delete),
    });
    let Response::Merged(merged) = next(&mut receiver).await else {
        panic!("expected the merge");
    };
    assert_eq!(merged.deleted.len(), 1, "the other copy's file");

    worker.dispatch(Request::DismissDuplicates(second.clone()));
    let Response::Dismissed(dismissed) = next(&mut receiver).await else {
        panic!("expected the dismissal");
    };
    assert_eq!(dismissed, second);

    worker.dispatch(Request::Books {
        generation: 1,
        query: BookQuery::default(),
    });
    let Response::Books { books, .. } = next(&mut receiver).await else {
        panic!("expected the listing");
    };
    assert_eq!(books.len(), 3);
    worker.dispatch(Request::FindDuplicates);
    let (_, response) = scanned(&mut receiver).await;
    assert!(
        matches!(response, Response::Duplicates(groups) if groups.is_empty()),
        "merged and dismissed"
    );

    worker.dispatch(Request::Merge {
        keep: second[0],
        others: vec![second[1]],
        action: MergeOthers::Attach,
    });
    let Response::Failed(message) = next(&mut receiver).await else {
        panic!("expected a refusal");
    };
    assert!(
        message.contains("already has a file in epub format"),
        "{message}"
    );
    drop(worker);

    // A vanished library: the scan reports why.
    let (sender, mut receiver) = unbounded_channel();
    let library = Library::open(&dir.join("library")).unwrap();
    let worker = Worker::new(library, options, Picker::halfblocks(), sender);
    fs::remove_dir_all(&dir).unwrap();
    worker.dispatch(Request::FindDuplicates);
    let (_, response) = scanned(&mut receiver).await;
    assert!(matches!(response, Response::ScanFailed(_)));
}
