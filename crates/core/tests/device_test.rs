//! Sending books to e-readers through the public API: detection, format
//! choice, image optimisation, image removal, skipping unchanged copies and
//! removal from the device.

mod common;

use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use common::{TempDir, gradient_png, write_cb7, write_illustrated_epub};
use exlibrust_core::{
    BookId, BookQuery, Device, DeviceProfile, EpubRecord, Error, ImageChoice, ImportOptions,
    Library, LibraryMode, Limits, RemoveFiles, SendOptions, SendOutcome, SendStage,
    device::{detect_in, effective_profiles},
};

const COMIC_INFO: &str =
    "<ComicInfo><Series>Akira</Series><Number>1</Number><Writer>Otomo</Writer></ComicInfo>";

struct Setup {
    dir: TempDir,
    library: Library,
    epub: BookId,
    comic: BookId,
    kobo: Device,
}

fn setup() -> Setup {
    let dir = TempDir::new();
    let sources = dir.join("sources");
    fs::create_dir_all(&sources).unwrap();
    write_illustrated_epub(&sources.join("illustrated.epub"));
    write_cb7(
        &sources.join("akira.cb7"),
        &[
            ("pages/p10.png", &gradient_png(1200, 1600)),
            ("pages/p2.png", &gradient_png(300, 400)),
            ("ComicInfo.xml", COMIC_INFO.as_bytes()),
        ],
    );
    let mut library = Library::create(&dir.join("library"), LibraryMode::Referenced).unwrap();
    library
        .import(&[sources], &ImportOptions::default(), &|_| {})
        .unwrap();
    let books = library.books(&BookQuery::default()).unwrap();
    let id = |title: &str| {
        books
            .iter()
            .find(|book| book.title.as_deref() == Some(title))
            .unwrap()
            .id
    };
    let root = dir.join("KOBOeReader");
    fs::create_dir_all(root.join(".kobo")).unwrap();
    let devices = detect_in(&[root, dir.join("library")], &effective_profiles(&[]));
    assert_eq!(devices.len(), 1, "only the Kobo is recognised");
    Setup {
        epub: id("Illustrated"),
        comic: id("Akira #1"),
        kobo: devices.into_iter().next().unwrap(),
        library,
        dir,
    }
}

fn sent_path(outcome: &SendOutcome) -> PathBuf {
    match outcome {
        SendOutcome::Sent { path, .. } => path.clone(),
        SendOutcome::Unchanged { .. } => panic!("expected a send, got {outcome:?}"),
    }
}

/// Entry names, in order, and whether each is stored uncompressed.
fn zip_entries(path: &Path) -> Vec<(String, bool)> {
    let mut archive = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    (0..archive.len())
        .map(|index| {
            let file = archive.by_index(index).unwrap();
            (
                file.name().unwrap().into_owned(),
                file.compression() == zip::CompressionMethod::Stored,
            )
        })
        .collect()
}

fn zip_read(path: &Path, name: &str) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    let mut data = Vec::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_end(&mut data)
        .unwrap();
    data
}

#[test]
fn test_epub_is_optimised_and_stripped_of_images() {
    let setup = setup();
    let options = SendOptions {
        images: ImageChoice::CoverOnly,
        ..SendOptions::default()
    };
    let estimate = setup
        .library
        .estimate_send(setup.epub, &setup.kobo, &options, Limits::default())
        .unwrap();
    assert!(estimate.estimated < estimate.original / 2, "{estimate:?}");

    let stages = std::sync::Mutex::new(Vec::new());
    let outcome = setup
        .library
        .send_to_device(
            setup.epub,
            &setup.kobo,
            &options,
            Limits::default(),
            &|progress| {
                stages.lock().unwrap().push(progress.stage);
            },
        )
        .unwrap();
    let path = sent_path(&outcome);
    assert_eq!(
        path,
        setup
            .dir
            .join("KOBOeReader/Books/Ann Author/Illustrated.epub")
    );
    let stages = stages.into_inner().unwrap();
    assert_eq!(stages.first(), Some(&SendStage::Preparing));
    assert_eq!(stages.last(), Some(&SendStage::Copying));

    let entries = zip_entries(&path);
    assert_eq!(
        entries[0],
        ("mimetype".to_owned(), true),
        "mimetype first and stored"
    );
    let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
    assert!(names.contains(&"OEBPS/images/cover.png"));
    assert!(
        !names.iter().any(|name| name.contains("plate")),
        "{names:?}"
    );
    let chapter = String::from_utf8(zip_read(&path, "OEBPS/text.xhtml")).unwrap();
    assert!(
        !chapter.contains("plate") && chapter.contains("images/cover.png"),
        "{chapter}"
    );
    assert!(chapter.contains("Text &amp; more."));
    let package = String::from_utf8(zip_read(&path, "OEBPS/content.opf")).unwrap();
    assert!(!package.contains("plate") && package.contains("cover-image"));

    let cover = image::load_from_memory(&zip_read(&path, "OEBPS/images/cover.png")).unwrap();
    assert!(
        cover.width() <= 1072 && cover.height() <= 1448,
        "fits the Kobo screen"
    );
    assert_eq!(cover.color(), image::ColorType::L8, "greyscale e-ink");
    let record = EpubRecord::open(&path).unwrap();
    assert_eq!(record.chapters().len(), 1, "still a valid EPUB");
}

#[test]
fn test_unchanged_copies_are_skipped_and_can_be_removed() {
    let setup = setup();
    let send = |options: &SendOptions| {
        setup
            .library
            .send_to_device(setup.epub, &setup.kobo, options, Limits::default(), &|_| {})
            .unwrap()
    };
    let path = sent_path(&send(&SendOptions::default()));
    assert!(
        setup
            .library
            .is_on_device(setup.epub, &setup.kobo, &SendOptions::default())
            .unwrap()
    );
    assert!(matches!(
        send(&SendOptions::default()),
        SendOutcome::Unchanged { .. }
    ));
    let forced = SendOptions {
        force: true,
        ..SendOptions::default()
    };
    assert_eq!(sent_path(&send(&forced)), path);
    let stripped = SendOptions {
        images: ImageChoice::CoverOnly,
        ..SendOptions::default()
    };
    assert!(
        !setup
            .library
            .is_on_device(setup.epub, &setup.kobo, &stripped)
            .unwrap(),
        "other settings"
    );
    sent_path(&send(&stripped));
    fs::remove_file(&path).unwrap();
    sent_path(&send(&stripped)); // deleted on the device: sent again

    let copies = setup.library.device_copies(&setup.kobo.key).unwrap();
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].title.as_deref(), Some("Illustrated"));
    assert_eq!(
        copies[0].path,
        PathBuf::from("Books/Ann Author/Illustrated.epub")
    );
    assert_eq!(copies[0].size, fs::metadata(&path).unwrap().len());

    assert!(
        setup
            .library
            .remove_from_device(setup.epub, &setup.kobo)
            .unwrap()
    );
    assert!(
        !path.exists() && !path.parent().unwrap().exists(),
        "empty author folder removed"
    );
    assert!(setup.kobo.books_folder().is_dir(), "the books folder stays");
    assert!(
        !setup
            .library
            .remove_from_device(setup.epub, &setup.kobo)
            .unwrap()
    );
    assert!(
        setup
            .library
            .device_copies(&setup.kobo.key)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn test_cb7_becomes_a_greyscale_cbz_with_ordered_pages() {
    let setup = setup();
    let estimate = setup
        .library
        .estimate_send(
            setup.comic,
            &setup.kobo,
            &SendOptions::default(),
            Limits::default(),
        )
        .unwrap();
    assert!(estimate.estimated < estimate.original, "{estimate:?}");
    let path = sent_path(
        &setup
            .library
            .send_to_device(
                setup.comic,
                &setup.kobo,
                &SendOptions::default(),
                Limits::default(),
                &|_| {},
            )
            .unwrap(),
    );
    assert_eq!(path.extension().unwrap(), "cbz", "Kobo has no CB7 support");
    let names: Vec<String> = zip_entries(&path)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names, ["ComicInfo.xml", "0001.jpg", "0002.jpg"]);
    assert_eq!(zip_read(&path, "ComicInfo.xml"), COMIC_INFO.as_bytes());
    let first = image::load_from_memory(&zip_read(&path, "0001.jpg")).unwrap();
    assert_eq!(
        (first.width(), first.height()),
        (300, 400),
        "p2 first, not upscaled"
    );
    let second = image::load_from_memory(&zip_read(&path, "0002.jpg")).unwrap();
    assert!(second.height() <= 1448 && second.width() <= 1072);
    assert_eq!(second.color(), image::ColorType::L8);
}

#[test]
fn test_plain_copy_png_pages_and_unsupported_devices() {
    let setup = setup();
    let mut profile = DeviceProfile::preset("generic").unwrap();
    profile.formats.push(exlibrust_core::BookFormat::Cb7);
    profile.image_format = exlibrust_core::ImageFormat::Png;
    let stick = Device::new(setup.dir.join("STICK"), profile);
    let plain = SendOptions {
        optimise: false,
        ..SendOptions::default()
    };
    let path = sent_path(
        &setup
            .library
            .send_to_device(setup.comic, &stick, &plain, Limits::default(), &|_| {})
            .unwrap(),
    );
    let source = setup.library.book(setup.comic).unwrap().files[0]
        .path
        .clone();
    assert_eq!(
        fs::read(&path).unwrap(),
        fs::read(source).unwrap(),
        "copied as is"
    );
    let estimate = setup
        .library
        .estimate_send(setup.comic, &stick, &plain, Limits::default())
        .unwrap();
    assert_eq!(estimate.estimated, estimate.original);

    let mut profile = DeviceProfile::preset("generic").unwrap();
    profile.image_format = exlibrust_core::ImageFormat::Png;
    let png_device = Device::new(setup.dir.join("PNG"), profile);
    let path = sent_path(
        &setup
            .library
            .send_to_device(
                setup.comic,
                &png_device,
                &SendOptions::default(),
                Limits::default(),
                &|_| {},
            )
            .unwrap(),
    );
    let names: Vec<String> = zip_entries(&path)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert!(
        names.iter().filter(|name| name.ends_with(".png")).count() == 2,
        "{names:?}"
    );

    let kindle = Device::new(
        setup.dir.join("Kindle"),
        DeviceProfile::preset("kindle").unwrap(),
    );
    assert!(matches!(
        setup.library.send_to_device(
            setup.epub,
            &kindle,
            &SendOptions::default(),
            Limits::default(),
            &|_| {}
        ),
        Err(Error::UnsupportedOnDevice { format: "epub", .. })
    ));
    assert!(matches!(
        setup.library.estimate_send(
            setup.comic,
            &kindle,
            &SendOptions::default(),
            Limits::default()
        ),
        Err(Error::UnsupportedOnDevice { format: "cb7", .. })
    ));
}

#[test]
fn test_removed_books_and_missing_files() {
    let mut setup = setup();
    setup
        .library
        .send_to_device(
            setup.epub,
            &setup.kobo,
            &SendOptions::default(),
            Limits::default(),
            &|_| {},
        )
        .unwrap();
    setup.library.remove(setup.epub, RemoveFiles::Keep).unwrap();
    assert!(
        setup
            .library
            .device_copies(&setup.kobo.key)
            .unwrap()
            .is_empty(),
        "cascade"
    );

    let source = setup.library.book(setup.comic).unwrap().files[0]
        .path
        .clone();
    fs::remove_file(source).unwrap();
    assert!(matches!(
        setup.library.send_to_device(
            setup.comic,
            &setup.kobo,
            &SendOptions::default(),
            Limits::default(),
            &|_| {}
        ),
        Err(Error::Io(_))
    ));
    assert!(matches!(
        setup.library.send_to_device(
            BookId(999),
            &setup.kobo,
            &SendOptions::default(),
            Limits::default(),
            &|_| {}
        ),
        Err(Error::BookNotFound(999))
    ));
}

#[test]
fn test_book_images_lists_the_cover_first_with_sizes() {
    let setup = setup();
    let images = setup
        .library
        .book_images(setup.epub, Limits::default())
        .unwrap();
    let names: Vec<&str> = images.iter().map(|image| image.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "OEBPS/images/cover.png",
            "OEBPS/images/plate 1.png",
            "OEBPS/images/plate2.png"
        ]
    );
    assert!(images[0].cover && !images[1].cover && !images[2].cover);
    assert!(
        images
            .iter()
            .all(|image| image.size > 0 && image.media_type == "image/png")
    );

    let data = setup
        .library
        .book_image(setup.epub, "OEBPS/images/plate2.png", Limits::default())
        .unwrap();
    let plate = image::load_from_memory(&data).unwrap();
    assert_eq!((plate.width(), plate.height()), (400, 300));
    assert!(matches!(
        setup
            .library
            .book_image(setup.epub, "OEBPS/text.xhtml", Limits::default()),
        Err(Error::Malformed { .. })
    ));

    assert!(
        setup
            .library
            .book_images(setup.comic, Limits::default())
            .unwrap()
            .is_empty(),
        "comic pages are always sent"
    );
    assert!(matches!(
        setup
            .library
            .book_image(setup.comic, "pages/p2.png", Limits::default()),
        Err(Error::Io(_))
    ));
}

#[test]
fn test_hand_picked_images_are_sent_and_estimated() {
    let setup = setup();
    let images = setup
        .library
        .book_images(setup.epub, Limits::default())
        .unwrap();
    let kept = BTreeSet::from(["OEBPS/images/plate2.png".to_owned()]);
    let choice = ImageChoice::from_kept(&images, &kept);
    assert_eq!(choice, ImageChoice::Only(kept.clone()));
    let options = |images| SendOptions {
        images,
        ..SendOptions::default()
    };
    let estimated = |images| {
        setup
            .library
            .estimate_send(setup.epub, &setup.kobo, &options(images), Limits::default())
            .unwrap()
            .estimated
    };
    let none = estimated(ImageChoice::Only(BTreeSet::new()));
    let picked = estimated(choice.clone());
    let cover = estimated(ImageChoice::CoverOnly);
    let all = estimated(ImageChoice::All);
    assert!(
        none < picked && picked < cover && cover < all,
        "{none} {picked} {cover} {all}"
    );

    let picked_options = options(choice);
    let path = sent_path(
        &setup
            .library
            .send_to_device(
                setup.epub,
                &setup.kobo,
                &picked_options,
                Limits::default(),
                &|_| {},
            )
            .unwrap(),
    );
    let names: Vec<String> = zip_entries(&path)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert!(
        names.contains(&"OEBPS/images/plate2.png".to_owned()),
        "{names:?}"
    );
    assert!(
        !names
            .iter()
            .any(|name| name.ends_with("cover.png") || name.ends_with("plate 1.png")),
        "{names:?}"
    );
    let chapter = String::from_utf8(zip_read(&path, "OEBPS/text.xhtml")).unwrap();
    assert!(
        chapter.contains("images/plate2.png") && !chapter.contains("cover.png"),
        "{chapter}"
    );
    let package = String::from_utf8(zip_read(&path, "OEBPS/content.opf")).unwrap();
    assert!(!package.contains("cover-image") && package.contains("plate2.png"));
    assert_eq!(EpubRecord::open(&path).unwrap().chapters().len(), 1);

    assert!(
        setup
            .library
            .is_on_device(setup.epub, &setup.kobo, &picked_options)
            .unwrap()
    );
    assert!(
        !setup
            .library
            .is_on_device(setup.epub, &setup.kobo, &options(ImageChoice::CoverOnly))
            .unwrap(),
        "another choice"
    );
    assert!(
        !setup
            .library
            .is_on_device(
                setup.epub,
                &setup.kobo,
                &options(ImageChoice::Only(BTreeSet::new()))
            )
            .unwrap(),
        "another hand-picked set"
    );
}
