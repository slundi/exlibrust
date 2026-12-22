//! Worker tests: import, listing, loading, saving and removing books.

use std::{fs, io::Write};

use exlibrust_core::{LibraryMode, SortKey};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use super::*;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "exlibrust-tui-worker-{name}-{}",
            std::process::id()
        ));
        if path.exists() {
            fs::remove_dir_all(&path).unwrap();
        }
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

/// A CBZ with one PNG page and a ComicInfo.xml.
fn write_cbz(path: &std::path::Path, series: &str) {
    let mut page = Vec::new();
    image::RgbImage::from_pixel(30, 45, image::Rgb([200, 30, 30]))
        .write_to(
            &mut std::io::Cursor::new(&mut page),
            image::ImageFormat::Png,
        )
        .unwrap();
    let info = format!(
        "<ComicInfo><Series>{series}</Series><Number>1</Number><Writer>Someone</Writer></ComicInfo>"
    );
    let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, content) in [
        ("01.png", page.as_slice()),
        ("ComicInfo.xml", info.as_bytes()),
    ] {
        zip.start_file(name, options).unwrap();
        zip.write_all(content).unwrap();
    }
    zip.finish().unwrap();
}

async fn next(receiver: &mut UnboundedReceiver<Message>) -> Response {
    loop {
        match receiver.recv().await.expect("worker channel open") {
            Message::Worker(Response::Progress(_)) => {}
            Message::Worker(response) => return response,
            Message::Terminal(_) | Message::InputClosed => panic!("unexpected input"),
        }
    }
}

fn worker(dir: &TempDir) -> (Worker, UnboundedReceiver<Message>) {
    let library = Library::create(&dir.0.join("library"), LibraryMode::Managed).unwrap();
    let (sender, receiver) = unbounded_channel();
    let worker = Worker::new(
        library,
        ImportOptions::default(),
        Picker::halfblocks(),
        sender,
    );
    (worker, receiver)
}

async fn books(worker: &Worker, receiver: &mut UnboundedReceiver<Message>) -> Vec<BookSummary> {
    worker.dispatch(Request::Books {
        generation: 3,
        query: BookQuery {
            sort: SortKey::Title,
            ..BookQuery::default()
        },
    });
    match next(receiver).await {
        Response::Books { generation, books } => {
            assert_eq!(generation, 3);
            books
        }
        _ => panic!("expected books"),
    }
}

#[tokio::test]
async fn test_sync_folder_imports_new_books_of_a_referenced_library() {
    let dir = TempDir::new("sync");
    let folder = dir.0.join("Lecture");
    fs::create_dir_all(&folder).unwrap();
    write_cbz(&folder.join("saga.cbz"), "Saga");
    let library = Library::create(&folder, LibraryMode::Referenced).unwrap();
    let (sender, mut receiver) = unbounded_channel();
    let worker = Worker::new(
        library,
        ImportOptions::default(),
        Picker::halfblocks(),
        sender,
    );

    worker.dispatch(Request::SyncFolder);
    let Response::Synced(counts) = next(&mut receiver).await else {
        panic!("expected a sync report");
    };
    assert_eq!(counts.added, 1, "{counts:?}");
    assert_eq!(books(&worker, &mut receiver).await.len(), 1);

    fs::remove_file(folder.join("saga.cbz")).unwrap();
    worker.dispatch(Request::SyncFolder);
    let Response::Synced(counts) = next(&mut receiver).await else {
        panic!("expected a sync report");
    };
    assert_eq!((counts.added, counts.missing), (0, 1));
}

#[tokio::test]
async fn test_import_in_place_keeps_files_outside_the_library() {
    let dir = TempDir::new("in-place");
    let sources = dir.0.join("Lecture");
    fs::create_dir_all(&sources).unwrap();
    write_cbz(&sources.join("saga.cbz"), "Saga");
    let (worker, mut receiver) = worker(&dir);

    worker.dispatch(Request::Import {
        paths: vec![sources.clone()],
        in_place: true,
    });
    assert!(matches!(
        next(&mut receiver).await,
        Response::Imported { added: 1, .. }
    ));
    let id = books(&worker, &mut receiver).await[0].id;
    worker.dispatch(Request::Book(id));
    let Response::Book { book, .. } = next(&mut receiver).await else {
        panic!("expected a book");
    };
    assert!(!book.files[0].managed);
    assert_eq!(
        book.files[0].path,
        fs::canonicalize(sources.join("saga.cbz")).unwrap()
    );
}

#[tokio::test]
async fn test_import_list_load_save_and_remove() {
    let dir = TempDir::new("flow");
    let sources = dir.0.join("sources");
    fs::create_dir_all(&sources).unwrap();
    write_cbz(&sources.join("saga.cbz"), "Saga");
    fs::write(sources.join("broken.cbz"), b"PK\x03\x04 not a zip").unwrap();
    let (worker, mut receiver) = worker(&dir);

    worker.dispatch(Request::Import {
        paths: vec![sources],
        in_place: false,
    });
    let Response::Imported {
        added,
        duplicates,
        failures,
    } = next(&mut receiver).await
    else {
        panic!("expected an import report");
    };
    assert_eq!((added, duplicates, failures), (1, 0, 1));

    let listed = books(&worker, &mut receiver).await;
    assert_eq!(listed.len(), 1);
    let id = listed[0].id;

    worker.dispatch(Request::Book(id));
    let Response::Book { book, cover } = next(&mut receiver).await else {
        panic!("expected a book");
    };
    assert_eq!(book.metadata.series.as_deref(), Some("Saga"));
    assert!(cover.is_some(), "the cover thumbnail is decoded");

    let mut metadata = book.metadata.clone();
    metadata.title = Some("Saga, the first".into());
    worker.dispatch(Request::Save {
        id,
        metadata: Box::new(metadata),
        lock: FieldSet::TITLE,
    });
    assert!(matches!(next(&mut receiver).await, Response::Saved(saved) if saved == id));
    assert_eq!(
        books(&worker, &mut receiver).await[0].title.as_deref(),
        Some("Saga, the first")
    );

    worker.dispatch(Request::CheckFiles);
    assert!(matches!(
        next(&mut receiver).await,
        Response::Checked {
            missing: 0,
            restored: 0
        }
    ));

    worker.dispatch(Request::Remove {
        id,
        files: RemoveFiles::Delete,
    });
    assert!(matches!(next(&mut receiver).await, Response::Removed(removed) if removed == id));
    worker.dispatch(Request::Book(id));
    let Response::Failed(message) = next(&mut receiver).await else {
        panic!("expected a failure");
    };
    assert!(message.contains("no book with id"), "{message}");
}

// Windows cannot delete the database while the worker holds it open.
#[cfg(unix)]
#[tokio::test]
async fn test_import_into_a_vanished_library_fails() {
    let dir = TempDir::new("vanished");
    let (worker, mut receiver) = worker(&dir);
    fs::remove_dir_all(dir.0.join("library/.exlibrust")).unwrap();
    worker.dispatch(Request::Import {
        paths: vec![dir.0.clone()],
        in_place: false,
    });
    let Response::ImportFailed(message) = next(&mut receiver).await else {
        panic!("expected an import failure");
    };
    assert!(message.contains("cannot open the library"), "{message}");
}

#[test]
fn test_import_request_is_rejected_by_run() {
    let dir = TempDir::new("run");
    let library = Library::create(&dir.0.join("library"), LibraryMode::Managed).unwrap();
    let (resize, _requests) = unbounded_channel();
    let result = run(
        &Mutex::new(library),
        Request::Import {
            paths: Vec::new(),
            in_place: false,
        },
        &Picker::halfblocks(),
        &resize,
    );
    assert!(result.is_err());
}
