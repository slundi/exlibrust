//! Headless command tests on libraries and e-readers built in temporary
//! folders (fixtures generated in code).

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use exlibrust_core::{
    BookFormat, BookId, BookQuery, Config, Device, DeviceProfile, FieldSet, ImportOptions, Library,
    LibraryMode, Limits, Position, SendOptions, SortKey,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use super::*;
use crate::cli::Command;

pub(super) struct TempDir(pub(super) PathBuf);

impl TempDir {
    pub(super) fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "exlibrust-tui-commands-{name}-{}",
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
pub(super) fn write_cbz(path: &Path, series: &str, number: u32, writer: &str) {
    write_coloured_cbz(path, series, number, writer, [200, 30, 30]);
}

/// [`write_cbz`] with a page of another colour: the same book in a
/// different file.
fn write_coloured_cbz(path: &Path, series: &str, number: u32, writer: &str, colour: [u8; 3]) {
    let mut page = Vec::new();
    image::RgbImage::from_pixel(60, 90, image::Rgb(colour))
        .write_to(
            &mut std::io::Cursor::new(&mut page),
            image::ImageFormat::Png,
        )
        .unwrap();
    let info = format!(
        "<ComicInfo><Series>{series}</Series><Number>{number}</Number><Writer>{writer}</Writer>\
         <Summary>A \"quoted\" summary.</Summary></ComicInfo>"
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

/// Captured standard output and error.
#[derive(Default)]
pub(super) struct Captured {
    out: Vec<u8>,
    err: Vec<u8>,
}

impl Captured {
    pub(super) fn output(&mut self) -> Output<'_> {
        Output {
            out: &mut self.out,
            err: &mut self.err,
            progress: false,
        }
    }

    pub(super) fn out(&self) -> String {
        String::from_utf8(self.out.clone()).unwrap()
    }

    pub(super) fn err(&self) -> String {
        String::from_utf8(self.err.clone()).unwrap()
    }
}

/// A library with two comics (Saga #1 by Vaughan, Akira #2 by Otomo).
fn library_with_books(dir: &TempDir) -> (Library, Vec<BookId>) {
    write_cbz(&dir.0.join("saga.cbz"), "Saga", 1, "Brian K. Vaughan");
    write_cbz(&dir.0.join("akira.cbz"), "Akira", 2, "Katsuhiro Otomo");
    let mut library = Library::create(&dir.0.join("library"), LibraryMode::Managed).unwrap();
    let mut captured = Captured::default();
    let status = import(
        &mut library,
        &ImportOptions::default(),
        &[dir.0.join("saga.cbz"), dir.0.join("akira.cbz")],
        false,
        &mut captured.output(),
    )
    .unwrap();
    assert_eq!(status, Status::Success);
    assert_eq!(captured.out(), "Added 2 books.\n");
    let ids = library
        .books(&BookQuery::default())
        .unwrap()
        .iter()
        .map(|book| book.id)
        .collect();
    (library, ids)
}

fn reader_profile(root: &Path) -> DeviceProfile {
    let mut profile = DeviceProfile::preset("generic").unwrap();
    profile.name = "reader".to_owned();
    profile.formats = vec![BookFormat::Cbz];
    profile.folder = "Books".to_owned();
    profile.path = Some(root.to_path_buf());
    profile
}

#[test]
fn test_import_reports_duplicates_and_failures() {
    let dir = TempDir::new("import");
    let (mut library, ids) = library_with_books(&dir);
    fs::write(dir.0.join("broken.cbz"), b"not a zip").unwrap();

    let mut captured = Captured::default();
    let status = import(
        &mut library,
        &ImportOptions::default(),
        &[dir.0.join("saga.cbz"), dir.0.join("broken.cbz")],
        false,
        &mut captured.output(),
    )
    .unwrap();
    assert_eq!(status, Status::PartialFailure);
    let out = captured.out();
    assert!(out.starts_with("No new book.\nSkipped "), "{out}");
    assert!(out.contains("saga.cbz: same file as book"), "{out}");
    assert!(captured.err().starts_with("Failed "), "{}", captured.err());
    assert!(captured.err().contains("broken.cbz"));

    let mut captured = Captured::default();
    import(
        &mut library,
        &ImportOptions::default(),
        &[dir.0.join("akira.cbz")],
        true,
        &mut captured.output(),
    )
    .unwrap();
    let out = captured.out();
    assert!(out.contains("\"added\": []"), "{out}");
    assert!(out.contains("\"reason\": \"same_file\""), "{out}");
    assert!(out.contains(&format!("\"existing\": {}", ids[0])), "{out}");
    assert!(out.contains("\"failures\": []"), "{out}");
}

#[test]
fn test_import_of_one_book_shows_its_id() {
    let dir = TempDir::new("import-one");
    write_cbz(&dir.0.join("one.cbz"), "One", 1, "Someone");
    let mut library = Library::create(&dir.0.join("library"), LibraryMode::Referenced).unwrap();
    let mut captured = Captured::default();
    import(
        &mut library,
        &ImportOptions::default(),
        &[dir.0.join("one.cbz")],
        false,
        &mut captured.output(),
    )
    .unwrap();
    assert!(
        captured.out().starts_with("Added 1 book (ID "),
        "{}",
        captured.out()
    );
}

#[test]
fn test_list_as_table_and_json() {
    let dir = TempDir::new("list");
    let (library, ids) = library_with_books(&dir);
    let mut out = Vec::new();
    list(&library, &BookQuery::default(), false, &mut out).unwrap();
    let table = String::from_utf8(out).unwrap();
    let lines: Vec<_> = table.lines().collect();
    assert_eq!(lines.len(), 3, "{table}");
    assert!(lines[0].starts_with("ID  Title"), "{table}");
    assert!(lines[1].contains("Akira #2") && lines[1].contains("Katsuhiro Otomo"));
    assert!(lines[2].contains("Saga #1") && lines[2].ends_with("cbz"));

    let query = BookQuery {
        search: Some("vaughan".to_owned()),
        sort: SortKey::Author,
        descending: true,
    };
    let mut out = Vec::new();
    list(&library, &query, true, &mut out).unwrap();
    let json = String::from_utf8(out).unwrap();
    assert!(json.starts_with("[\n  {\n    \"id\": "), "{json}");
    assert!(
        json.contains("\"authors\": [\n      \"Brian K. Vaughan\"\n    ]"),
        "{json}"
    );
    assert!(json.contains("\"series_index\": 1"), "{json}");
    assert!(json.contains("\"kind\": \"comic\"") && json.contains("\"format\": \"cbz\""));
    assert!(!json.contains("Otomo"), "filtered");
    assert!(ids.len() == 2);

    let empty = BookQuery {
        search: Some("nothing-matches".to_owned()),
        ..BookQuery::default()
    };
    let mut out = Vec::new();
    list(&library, &empty, false, &mut out).unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), "No book.\n");
}

#[test]
fn test_info_as_text_and_json() {
    let dir = TempDir::new("info");
    let (library, _) = library_with_books(&dir);
    let saga = library.books(&BookQuery::default()).unwrap()[1].id;
    library
        .set_progress(saga, Position::default(), 0.42)
        .unwrap();

    let mut out = Vec::new();
    info(&library, saga, false, &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains(&format!("ID:        {saga}\n")), "{text}");
    assert!(text.contains("Authors:   Brian K. Vaughan\n"), "{text}");
    assert!(text.contains("Series:    Saga #1\n"), "{text}");
    assert!(text.contains("Kind:      comic\n"), "{text}");
    assert!(text.contains("Read:      42%\n"), "{text}");
    assert!(text.contains("(cbz, "), "{text}");
    assert!(text.ends_with("\nA \"quoted\" summary.\n"), "{text}");

    let mut out = Vec::new();
    info(&library, saga, true, &mut out).unwrap();
    let json = String::from_utf8(out).unwrap();
    assert!(
        json.contains("\"synopsis\": \"A \\\"quoted\\\" summary.\""),
        "{json}"
    );
    assert!(
        json.contains("\"progress\": 0.41999998688697815") || json.contains("\"progress\": 0.42")
    );
    assert!(json.contains("\"managed\": true") && json.contains("\"missing\": false"));
    assert!(json.contains("\"locked\": []"), "{json}");

    let error = info(&library, BookId(999), false, &mut Vec::new()).unwrap_err();
    assert_eq!(error.to_string(), "no book with id 999");
}

#[test]
fn test_devices_listing() {
    let dir = TempDir::new("devices");
    let mut out = Vec::new();
    devices(&[], false, &mut out).unwrap();
    assert!(
        String::from_utf8(out)
            .unwrap()
            .starts_with("No e-reader found.")
    );

    let device = Device::new(dir.0.join("KOBO"), reader_profile(&dir.0.join("KOBO")));
    let mut out = Vec::new();
    devices(std::slice::from_ref(&device), false, &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.starts_with("reader:KOBO\tKOBO (reader)\t"), "{text}");
    assert!(text.trim_end().ends_with("Books"), "{text}");

    let mut out = Vec::new();
    devices(&[device], true, &mut out).unwrap();
    let json = String::from_utf8(out).unwrap();
    assert!(json.contains("\"key\": \"reader:KOBO\""), "{json}");
    assert!(
        json.contains("\"formats\": [\n      \"cbz\"\n    ]"),
        "{json}"
    );
}

#[test]
fn test_devices_listing_shows_the_free_space() {
    let dir = TempDir::new("devices-free");
    let device = Device::new(dir.0.join("KOBO"), reader_profile(&dir.0.join("KOBO")));
    let mut out = Vec::new();
    devices(std::slice::from_ref(&device), false, &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    let columns: Vec<&str> = text.trim_end().split('\t').collect();
    assert_eq!(columns.len(), 4, "{text}");
    assert!(columns[2].ends_with(" free"), "{text}");

    let mut out = Vec::new();
    devices(&[device], true, &mut out).unwrap();
    let json = String::from_utf8(out).unwrap();
    let free = json
        .lines()
        .find_map(|line| line.trim().strip_prefix("\"free\": "))
        .expect("a free field");
    assert!(free.trim_end_matches(',').parse::<u64>().is_ok(), "{json}");
}

#[test]
fn test_choose_device() {
    let first = Device::new(
        PathBuf::from("/media/KOBO"),
        DeviceProfile::preset("kobo").unwrap(),
    );
    let second = Device::new(
        PathBuf::from("/media/BOOX"),
        DeviceProfile::preset("boox").unwrap(),
    );
    let third = Device::new(
        PathBuf::from("/media/OTHER"),
        DeviceProfile::preset("boox").unwrap(),
    );
    let all = [first.clone(), second.clone(), third];

    assert!(
        choose_device(&[], None)
            .unwrap_err()
            .to_string()
            .contains("no e-reader found")
    );
    assert_eq!(
        choose_device(std::slice::from_ref(&first), None).unwrap(),
        &first
    );
    let error = choose_device(&all, None).unwrap_err().to_string();
    assert!(
        error.contains("several e-readers") && error.contains("kobo:KOBO"),
        "{error}"
    );
    assert_eq!(choose_device(&all, Some("KOBO")).unwrap(), &first);
    assert_eq!(choose_device(&all, Some("boox:boox")).unwrap(), &second);
    let error = choose_device(&all, Some("boox")).unwrap_err().to_string();
    assert!(error.contains("matches several"), "{error}");
    let error = choose_device(&all, Some("kindle")).unwrap_err().to_string();
    assert!(
        error.contains("no connected e-reader matches \"kindle\""),
        "{error}"
    );
}

#[test]
fn test_send_copies_skips_unchanged_and_reports_failures() {
    let dir = TempDir::new("send");
    let (library, ids) = library_with_books(&dir);
    let root = dir.0.join("READER");
    fs::create_dir_all(&root).unwrap();
    let device = Device::new(root.clone(), reader_profile(&root));
    let request = SendRequest {
        ids: &[ids[0], BookId(999)],
        device: &device,
        options: SendOptions::default(),
        limits: Limits::default(),
    };

    let mut captured = Captured::default();
    let status = send(&library, &request, &mut captured.output()).unwrap();
    assert_eq!(status, Status::PartialFailure);
    let out = captured.out();
    assert!(
        out.starts_with("Sent “Untitled” to READER: ") || out.starts_with("Sent “"),
        "{out}"
    );
    assert!(out.contains(&root.display().to_string()), "{out}");
    assert_eq!(captured.err(), "Failed book 999: no book with id 999\n");

    let request = SendRequest {
        ids: &ids[..1],
        ..request
    };
    let mut captured = Captured::default();
    assert_eq!(
        send(&library, &request, &mut captured.output()).unwrap(),
        Status::Success
    );
    assert!(
        captured.out().contains("is already on READER"),
        "{}",
        captured.out()
    );

    let mut epub_only = reader_profile(&root);
    epub_only.formats = vec![BookFormat::Epub];
    let device = Device::new(root.clone(), epub_only);
    let request = SendRequest {
        device: &device,
        ..request
    };
    let mut captured = Captured::default();
    assert_eq!(
        send(&library, &request, &mut captured.output()).unwrap(),
        Status::PartialFailure
    );
    assert!(captured.err().starts_with("Failed “"), "{}", captured.err());
}

#[test]
fn test_run_import_in_place_leaves_files_where_they_are() {
    let dir = TempDir::new("in-place");
    let mut config = Config::new().unwrap();
    config.library_path = dir.0.join("library");
    config.library_mode = LibraryMode::Managed;
    let source = dir.0.join("Lecture/book.cbz");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    write_cbz(&source, "Book", 1, "Author");

    let command = Command::Import {
        paths: vec![dir.0.join("Lecture")],
        in_place: true,
        json: false,
    };
    let mut captured = Captured::default();
    let status = run(command, &config, &mut captured.output()).unwrap();
    assert_eq!(status, Status::Success, "{}", captured.err());

    let library = Library::open(&config.library_path).unwrap();
    assert_eq!(library.mode(), LibraryMode::Managed);
    let id = library.books(&BookQuery::default()).unwrap()[0].id;
    let file = &library.book(id).unwrap().files[0];
    assert!(!file.managed);
    assert_eq!(file.path, fs::canonicalize(&source).unwrap());
}

#[test]
fn test_run_dispatches_and_needs_a_library() {
    let dir = TempDir::new("run");
    let mut config = Config::new().unwrap();
    config.library_path = dir.0.join("library");
    write_cbz(&dir.0.join("book.cbz"), "Book", 1, "Author");

    let list_command = Command::List {
        search: None,
        sort: SortKey::Title,
        reverse: false,
        json: false,
    };
    let mut captured = Captured::default();
    let error = run(list_command.clone(), &config, &mut captured.output()).unwrap_err();
    assert!(error.to_string().starts_with("no library in "), "{error}");

    let import_command = Command::Import {
        paths: vec![dir.0.join("book.cbz")],
        in_place: false,
        json: false,
    };
    let status = run(import_command, &config, &mut captured.output()).unwrap();
    assert_eq!(status, Status::Success);
    let status = run(list_command, &config, &mut captured.output()).unwrap();
    assert_eq!(status, Status::Success);
    assert!(captured.out().contains("Book #1"), "{}", captured.out());

    let id = Library::open(&config.library_path)
        .unwrap()
        .books(&BookQuery::default())
        .unwrap()[0]
        .id;
    let mut captured = Captured::default();
    run(
        Command::Info { id, json: true },
        &config,
        &mut captured.output(),
    )
    .unwrap();
    assert!(captured.out().contains("\"title\""));

    let mut captured = Captured::default();
    run(
        Command::Devices { json: true },
        &config,
        &mut captured.output(),
    )
    .unwrap();
    assert!(captured.out().starts_with('['), "{}", captured.out());

    let send_command = Command::Send {
        ids: vec![id],
        device: Some("no-such-reader".to_owned()),
        options: SendOptions::default(),
    };
    assert!(run(send_command, &config, &mut captured.output()).is_err());
    assert!(run(Command::Run, &config, &mut captured.output()).is_err());
}

#[test]
fn test_info_renders_an_html_synopsis_as_text() {
    let dir = TempDir::new("info-html");
    let (mut library, _) = library_with_books(&dir);
    let saga = library.books(&BookQuery::default()).unwrap()[1].id;
    let mut metadata = library.book(saga).unwrap().metadata;
    let html = "\n<div><p>\n<b>War</b> &amp; peace.<br/></p><p>&nbsp;</p><p>Second.</p></div>\n";
    metadata.synopsis = Some(html.into());
    library
        .set_metadata(saga, &metadata, FieldSet::SYNOPSIS)
        .unwrap();

    let mut out = Vec::new();
    info(&library, saga, false, &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.ends_with("\n\nWar & peace.\n\nSecond.\n"),
        "tags rendered, edges trimmed: {text}"
    );

    let mut out = Vec::new();
    info(&library, saga, true, &mut out).unwrap();
    let json = String::from_utf8(out).unwrap();
    assert!(
        json.contains("<b>War</b> &amp; peace."),
        "JSON keeps the source: {json}"
    );

    metadata.synopsis = Some("<p> </p>".into());
    library
        .set_metadata(saga, &metadata, FieldSet::SYNOPSIS)
        .unwrap();
    let mut out = Vec::new();
    info(&library, saga, false, &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(!text.ends_with("\n\n"), "no empty synopsis section: {text}");
}

#[test]
fn test_info_shows_the_year() {
    let dir = TempDir::new("info-year");
    let (mut library, _) = library_with_books(&dir);
    let saga = library.books(&BookQuery::default()).unwrap()[1].id;
    let mut metadata = library.book(saga).unwrap().metadata;
    assert!(metadata.year.is_none());
    let mut out = Vec::new();
    info(&library, saga, false, &mut out).unwrap();
    assert!(!String::from_utf8(out).unwrap().contains("Year:"));

    metadata.year = Some(2012);
    library
        .set_metadata(saga, &metadata, FieldSet::YEAR)
        .unwrap();
    let mut out = Vec::new();
    info(&library, saga, false, &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("Year:      2012\n"), "{text}");
    assert!(text.contains("Locked:    year\n"), "{text}");

    let mut out = Vec::new();
    info(&library, saga, true, &mut out).unwrap();
    let json = String::from_utf8(out).unwrap();
    assert!(json.contains("\"year\": 2012"), "{json}");
    assert!(json.contains("\"locked\": [\n    \"year\"\n  ]"), "{json}");
}

#[test]
fn test_duplicates_reports_groups_as_text_and_json() {
    let dir = TempDir::new("duplicates");
    let (mut library, ids) = library_with_books(&dir);
    let mut captured = Captured::default();
    let status = duplicates::report(
        &mut library,
        Limits::default(),
        false,
        &mut captured.output(),
    )
    .unwrap();
    assert_eq!(status, Status::Success);
    assert_eq!(captured.out(), "No duplicates found.\n");

    let rescan = dir.0.join("saga-rescan.cbz");
    write_coloured_cbz(&rescan, "Saga", 1, "Brian K. Vaughan", [10, 200, 10]);
    let options = ImportOptions {
        skip_duplicates: false,
        ..ImportOptions::default()
    };
    let report = library.import(&[rescan], &options, &|_| {}).unwrap();
    assert_eq!(report.added.len(), 1, "{:?}", report.failures);
    let (saga, copy) = (ids[1], report.added[0]);

    let mut captured = Captured::default();
    duplicates::report(
        &mut library,
        Limits::default(),
        false,
        &mut captured.output(),
    )
    .unwrap();
    let text = captured.out();
    assert!(
        text.ends_with("1 group of duplicates (2 books); * marks the copy to keep.\n"),
        "{text}"
    );
    assert!(
        text.contains("Saga #1 — Brian K. Vaughan · 1 page · score "),
        "{text}"
    );
    assert!(
        text.contains(&format!(" {saga}  ")) && text.contains(&format!(" {copy}  ")),
        "{text}"
    );
    assert!(text.contains("  * ") && text.contains("· score "), "{text}");
    assert!(
        text.contains("metadata fields") && text.contains("(cbz, "),
        "{text}"
    );

    let mut captured = Captured::default();
    duplicates::report(
        &mut library,
        Limits::default(),
        true,
        &mut captured.output(),
    )
    .unwrap();
    let json = captured.out();
    assert!(json.starts_with('['), "{json}");
    for expected in [
        "\"confidence\": ",
        "\"recommended\": ",
        "\"pages\": 1",
        "\"reason\": \"metadata\"",
        "\"reason\": \"format\"",
        "\"format\": \"cbz\"",
        "\"points\": ",
    ] {
        assert!(json.contains(expected), "{expected} in {json}");
    }
    assert!(captured.err().is_empty());
}

#[test]
fn test_duplicates_check_shows_what_an_import_would_do() {
    let dir = TempDir::new("duplicates-check");
    let (library, ids) = library_with_books(&dir);
    drop(library);
    let incoming = dir.0.join("incoming");
    fs::create_dir_all(&incoming).unwrap();
    fs::copy(dir.0.join("saga.cbz"), incoming.join("saga.cbz")).unwrap();
    write_cbz(&incoming.join("monster.cbz"), "Monster", 1, "Naoki Urasawa");
    fs::copy(
        incoming.join("monster.cbz"),
        incoming.join("zz-monster.cbz"),
    )
    .unwrap();
    fs::write(incoming.join("broken.cbz"), b"not a zip").unwrap();
    let mut config = Config::new().unwrap();
    config.library_path = dir.0.join("library");

    let mut captured = Captured::default();
    let status = run(
        Command::Duplicates {
            check: vec![incoming.clone()],
            json: false,
        },
        &config,
        &mut captured.output(),
    )
    .unwrap();
    assert_eq!(status, Status::PartialFailure, "the broken file");
    let text = captured.out();
    assert!(text.starts_with("Already in the library:\n"), "{text}");
    assert!(
        text.contains(&format!("saga.cbz: same file as book {} “", ids[1])),
        "{text}"
    );
    assert!(
        text.contains("Repeated in the checked files (only the first would be added):\n"),
        "{text}"
    );
    assert!(text.contains("zz-monster.cbz: same file as "), "{text}");
    assert!(
        text.contains("New:\n") && text.contains("monster.cbz\n"),
        "{text}"
    );
    assert!(
        text.ends_with("1 new, 1 already in the library, 1 repeated, 1 unreadable.\n"),
        "{text}"
    );
    let err = captured.err();
    assert!(
        err.starts_with("Failed ") && err.contains("broken.cbz"),
        "{err}"
    );

    let mut captured = Captured::default();
    run(
        Command::Duplicates {
            check: vec![incoming],
            json: true,
        },
        &config,
        &mut captured.output(),
    )
    .unwrap();
    let json = captured.out();
    for expected in [
        "\"new\": [".to_owned(),
        format!("\"existing\": {}", ids[1]),
        "\"reason\": \"same_file\"".to_owned(),
        "\"first\": ".to_owned(),
        "\"failures\": [".to_owned(),
    ] {
        assert!(json.contains(&expected), "{expected} in {json}");
    }
    assert_eq!(
        Library::open(&config.library_path)
            .unwrap()
            .books(&BookQuery::default())
            .unwrap()
            .len(),
        2,
        "nothing imported"
    );

    let mut captured = Captured::default();
    let status = run(
        Command::Duplicates {
            check: Vec::new(),
            json: false,
        },
        &config,
        &mut captured.output(),
    )
    .unwrap();
    assert_eq!(status, Status::Success);
    assert_eq!(captured.out(), "No duplicates found.\n");
}
