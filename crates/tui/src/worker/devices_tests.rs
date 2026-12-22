//! Worker tests for e-readers: detection of a configured reader, estimate,
//! send with progress, unchanged copies, listing and deletion.

use std::{fs, io::Write, path::Path};

use exlibrust_core::{
    BookFormat, BookId, Device, DeviceProfile, ImportOptions, Library, LibraryMode, SendOptions,
    SendOutcome,
};
use ratatui_image::picker::Picker;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use super::{Message, Request, Response, Worker, devices::is_device_request};

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "exlibrust-tui-devices-{name}-{}",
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

/// A CBZ with two large colour pages.
fn write_cbz(path: &Path) {
    let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for name in ["01.png", "02.png"] {
        let mut page = Vec::new();
        image::RgbImage::from_fn(600, 900, |column, row| {
            image::Rgb([(column % 256) as u8, (row % 256) as u8, 90])
        })
        .write_to(
            &mut std::io::Cursor::new(&mut page),
            image::ImageFormat::Png,
        )
        .unwrap();
        zip.start_file(name, options).unwrap();
        zip.write_all(&page).unwrap();
    }
    zip.finish().unwrap();
}

/// The next answer, skipping progress reports (counted in `progress`).
async fn next(receiver: &mut UnboundedReceiver<Message>, progress: &mut usize) -> Response {
    loop {
        let message = receiver.recv().await.expect("worker channel open");
        match message {
            Message::Worker(Response::SendProgress(_)) => *progress += 1,
            Message::Worker(Response::Progress(_)) => {}
            Message::Worker(response) => return response,
            Message::Terminal(_) | Message::InputClosed => panic!("unexpected input"),
        }
    }
}

fn profile(name: &str, root: &Path) -> DeviceProfile {
    let mut profile = DeviceProfile::preset("generic").unwrap();
    profile.name = name.to_owned();
    profile.width = 300;
    profile.height = 400;
    profile.formats = vec![BookFormat::Cbz];
    profile.folder = "Books".to_owned();
    profile.path = Some(root.to_path_buf());
    profile
}

#[tokio::test]
async fn test_detect_estimate_send_list_and_delete() {
    let dir = TempDir::new("flow");
    write_cbz(&dir.0.join("comic.cbz"));
    let root = dir.0.join("READER");
    fs::create_dir_all(&root).unwrap();
    let mut library = Library::create(&dir.0.join("library"), LibraryMode::Referenced).unwrap();
    let report = library
        .import(
            &[dir.0.join("comic.cbz")],
            &ImportOptions::default(),
            &|_| {},
        )
        .unwrap();
    let id = report.added[0];
    let (sender, mut receiver) = unbounded_channel();
    let worker = Worker::new(
        library,
        ImportOptions::default(),
        Picker::halfblocks(),
        sender,
    )
    .with_devices(vec![profile("reader", &root)]);
    let mut progress = 0;

    worker.dispatch(Request::Devices);
    let Response::Devices(devices) = next(&mut receiver, &mut progress).await else {
        panic!("expected devices");
    };
    let device = devices
        .into_iter()
        .find(|device| device.key == "reader:READER")
        .expect("the configured reader is found");
    let device = Box::new(device);

    worker.dispatch(Request::Estimate {
        id,
        device: device.clone(),
        options: SendOptions::default(),
    });
    let Response::Estimate { estimate, .. } = next(&mut receiver, &mut progress).await else {
        panic!("expected an estimate");
    };
    let (sizes, present) = estimate.unwrap();
    assert!(sizes.estimated < sizes.original && !present, "{sizes:?}");

    let send = Request::Send {
        id,
        title: "Comic".into(),
        device: device.clone(),
        options: SendOptions::default(),
    };
    worker.dispatch(send.clone());
    let Response::Sent {
        title,
        device: label,
        outcome,
    } = next(&mut receiver, &mut progress).await
    else {
        panic!("expected a send report");
    };
    assert_eq!((title.as_str(), label.as_str()), ("Comic", "READER"));
    let SendOutcome::Sent { path, .. } = outcome else {
        panic!("expected a copy, got {outcome:?}");
    };
    assert!(path.starts_with(root.join("Books")) && path.exists());
    assert!(progress > 0, "progress is reported");

    worker.dispatch(send);
    assert!(matches!(
        next(&mut receiver, &mut progress).await,
        Response::Sent {
            outcome: SendOutcome::Unchanged { .. },
            ..
        }
    ));

    worker.dispatch(Request::DeviceBooks(device.clone()));
    let Response::DeviceBooks {
        device: key,
        copies,
        ..
    } = next(&mut receiver, &mut progress).await
    else {
        panic!("expected the device books");
    };
    assert_eq!((key.as_str(), copies.len()), ("reader:READER", 1));

    worker.dispatch(Request::RemoveFromDevice { id, device });
    let Response::DeviceBooks { copies, .. } = next(&mut receiver, &mut progress).await else {
        panic!("expected the device books");
    };
    assert!(copies.is_empty() && !path.exists());
}

#[tokio::test]
async fn test_estimates_and_device_books_carry_the_free_space() {
    let dir = TempDir::new("free");
    write_cbz(&dir.0.join("comic.cbz"));
    let root = dir.0.join("READER");
    fs::create_dir_all(&root).unwrap();
    let mut library = Library::create(&dir.0.join("library"), LibraryMode::Referenced).unwrap();
    let report = library
        .import(
            &[dir.0.join("comic.cbz")],
            &ImportOptions::default(),
            &|_| {},
        )
        .unwrap();
    let (sender, mut receiver) = unbounded_channel();
    let worker = Worker::new(
        library,
        ImportOptions::default(),
        Picker::halfblocks(),
        sender,
    );
    let device = Box::new(Device::new(root.clone(), profile("reader", &root)));
    let expected = device
        .free_space()
        .expect("a temporary folder's free space");
    let mut progress = 0;

    worker.dispatch(Request::Estimate {
        id: report.added[0],
        device: device.clone(),
        options: SendOptions::default(),
    });
    let Response::Estimate { free, .. } = next(&mut receiver, &mut progress).await else {
        panic!("expected an estimate");
    };
    // Other tests write to the same file system meanwhile: only roughly equal.
    assert!(
        free.is_some_and(|free| free.abs_diff(expected) < 1 << 30),
        "{free:?}"
    );

    worker.dispatch(Request::DeviceBooks(device));
    let Response::DeviceBooks { free, copies, .. } = next(&mut receiver, &mut progress).await
    else {
        panic!("expected the device books");
    };
    assert!(copies.is_empty());
    assert!(
        free.is_some(),
        "the books folder is missing: its parent counts"
    );
}

#[tokio::test]
async fn test_unsupported_and_failed_sends_are_reported() {
    let dir = TempDir::new("failures");
    let library = Library::create(&dir.0.join("library"), LibraryMode::Managed).unwrap();
    let (sender, mut receiver) = unbounded_channel();
    let worker = Worker::new(
        library,
        ImportOptions::default(),
        Picker::halfblocks(),
        sender,
    );
    let mut progress = 0;
    let kindle = Box::new(Device::new(
        dir.0.join("Kindle"),
        DeviceProfile::preset("kindle").unwrap(),
    ));

    worker.dispatch(Request::Estimate {
        id: BookId(7),
        device: kindle.clone(),
        options: SendOptions::default(),
    });
    let Response::Estimate { estimate, .. } = next(&mut receiver, &mut progress).await else {
        panic!("expected an estimate");
    };
    assert!(estimate.unwrap_err().contains("no book with id 7"));

    worker.dispatch(Request::Send {
        id: BookId(7),
        title: "Ghost".into(),
        device: kindle.clone(),
        options: SendOptions::default(),
    });
    let Response::SendFailed(message) = next(&mut receiver, &mut progress).await else {
        panic!("expected a failure");
    };
    assert!(message.contains("no book with id 7"), "{message}");

    worker.dispatch(Request::RemoveFromDevice {
        id: BookId(7),
        device: kindle,
    });
    let Response::DeviceBooks { copies, .. } = next(&mut receiver, &mut progress).await else {
        panic!("expected the device books");
    };
    assert!(copies.is_empty());
}

#[test]
fn test_device_requests_are_routed_to_the_device_handler() {
    assert!(is_device_request(&Request::Devices));
    assert!(!is_device_request(&Request::CheckFiles));
    assert!(!is_device_request(&Request::Open(BookId(1))));
}

/// An EPUB with a declared cover and one plate (and a broken image).
fn write_epub(path: &Path) {
    let png = |width, height| {
        let mut data = Vec::new();
        image::RgbImage::from_pixel(width, height, image::Rgb([200, 30, 30]))
            .write_to(
                &mut std::io::Cursor::new(&mut data),
                image::ImageFormat::Png,
            )
            .unwrap();
        data
    };
    let container = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
<rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;
    let package = r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
<dc:identifier id="uid">urn:uuid:plates</dc:identifier><dc:title>Plates</dc:title><dc:language>en</dc:language>
</metadata>
<manifest>
<item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/>
<item id="cover" href="img/cover.png" media-type="image/png" properties="cover-image"/>
<item id="plate" href="img/plate.png" media-type="image/png"/>
<item id="broken" href="img/broken.png" media-type="image/png"/>
</manifest>
<spine><itemref idref="c1"/></spine>
</package>"#;
    let chapter = r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><p>Hi</p><img src="img/plate.png"/></body></html>"#;
    let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let files: [(&str, Vec<u8>); 7] = [
        ("mimetype", b"application/epub+zip".to_vec()),
        ("META-INF/container.xml", container.as_bytes().to_vec()),
        ("OEBPS/content.opf", package.as_bytes().to_vec()),
        ("OEBPS/c1.xhtml", chapter.as_bytes().to_vec()),
        ("OEBPS/img/cover.png", png(60, 90)),
        ("OEBPS/img/plate.png", png(80, 40)),
        ("OEBPS/img/broken.png", b"not an image".to_vec()),
    ];
    for (name, content) in files {
        zip.start_file(name, options).unwrap();
        zip.write_all(&content).unwrap();
    }
    zip.finish().unwrap();
}

#[tokio::test]
async fn test_book_images_and_thumbnails_for_the_send_dialog() {
    let dir = TempDir::new("images");
    write_epub(&dir.0.join("plates.epub"));
    write_cbz(&dir.0.join("comic.cbz"));
    let mut library = Library::create(&dir.0.join("library"), LibraryMode::Referenced).unwrap();
    let report = library
        .import(
            &[dir.0.join("plates.epub"), dir.0.join("comic.cbz")],
            &ImportOptions::default(),
            &|_| {},
        )
        .unwrap();
    assert_eq!(report.added.len(), 2, "{:?}", report.failures);
    let format = |id| library.book(id).unwrap().files[0].format;
    let (epub, comic) = match format(report.added[0]) {
        BookFormat::Epub => (report.added[0], report.added[1]),
        _ => (report.added[1], report.added[0]),
    };
    let (sender, mut receiver) = unbounded_channel();
    let worker = Worker::new(
        library,
        ImportOptions::default(),
        Picker::halfblocks(),
        sender,
    );
    let mut progress = 0;

    worker.dispatch(Request::BookImages(epub));
    let Response::BookImages { id, images } = next(&mut receiver, &mut progress).await else {
        panic!("expected the images");
    };
    let images = images.unwrap();
    let names: Vec<&str> = images.iter().map(|image| image.name.as_str()).collect();
    assert_eq!(id, epub);
    assert_eq!(
        names,
        [
            "OEBPS/img/cover.png",
            "OEBPS/img/broken.png",
            "OEBPS/img/plate.png"
        ]
    );
    assert!(images[0].cover);

    worker.dispatch(Request::ImageThumbnail {
        id: epub,
        name: "OEBPS/img/plate.png".into(),
        size: (20, 10),
    });
    let Response::ImageThumbnail { id, name, picture } = next(&mut receiver, &mut progress).await
    else {
        panic!("expected a thumbnail");
    };
    assert_eq!((id, name.as_str()), (epub, "OEBPS/img/plate.png"));
    let picture = picture.expect("drawn");
    assert!(picture.0.size().width <= 20 && picture.0.size().height <= 10);

    worker.dispatch(Request::ImageThumbnail {
        id: epub,
        name: "OEBPS/img/broken.png".into(),
        size: (20, 10),
    });
    assert!(matches!(
        next(&mut receiver, &mut progress).await,
        Response::ImageThumbnail { picture: None, .. }
    ));

    worker.dispatch(Request::BookImages(comic));
    let Response::BookImages { images, .. } = next(&mut receiver, &mut progress).await else {
        panic!("expected the images");
    };
    assert!(images.unwrap().is_empty(), "comic pages are always sent");

    worker.dispatch(Request::BookImages(BookId(99)));
    let Response::BookImages { images, .. } = next(&mut receiver, &mut progress).await else {
        panic!("expected the images");
    };
    assert!(images.unwrap_err().contains("no book with id 99"));
}

#[test]
fn test_image_requests_are_device_requests() {
    assert!(is_device_request(&Request::BookImages(BookId(1))));
    assert!(is_device_request(&Request::ImageThumbnail {
        id: BookId(1),
        name: "a.png".into(),
        size: (1, 1),
    }));
}
