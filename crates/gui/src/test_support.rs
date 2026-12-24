//! Test fixtures built in code: a temporary library holding an EPUB (two
//! chapters, an image, links) and a CBZ (portrait and landscape pages),
//! opened as an [`AppState`] with an offline HTTP client.

use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
};

use exlibrust_core::{
    ApiKeys, BookFormat, BookId, BookQuery, Config, HttpClient, HttpOptions, LibraryMode,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::state::{AppState, Online};

const CONTAINER: &str = r#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
const PACKAGE: &str = r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="uid">urn:uuid:dune</dc:identifier><dc:title>Dune</dc:title><dc:creator>Frank Herbert</dc:creator><dc:language>en</dc:language></metadata><manifest><item id="one" href="one.xhtml" media-type="application/xhtml+xml"/><item id="two" href="two.xhtml" media-type="application/xhtml+xml"/><item id="img" href="images/sand.png" media-type="image/png"/><item id="css" href="style.css" media-type="text/css"/></manifest><spine><itemref idref="one"/><itemref idref="two"/></spine></package>"#;
const CHAPTER_ONE: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>One</title></head><body><h1>Arrakis</h1><p>The spice must flow. <a href="two.xhtml#end">On</a>, <a href="https://example.org/dune">web</a>.</p><img src="images/sand.png" alt="sand"/></body></html>"#;
const CHAPTER_TWO: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Two</title></head><body><h1>Caladan</h1><p id="end">The sleeper must awaken.</p></body></html>"#;

/// A temporary library with one EPUB ("Dune") and one CBZ ("Saga"),
/// removed on drop.
pub struct Fixture {
    /// Temporary folder (sources and library).
    pub dir: PathBuf,
    /// The opened state.
    pub state: AppState,
    /// Id of the EPUB.
    pub epub: BookId,
    /// Id of the CBZ.
    pub comic: BookId,
}

impl Fixture {
    /// Builds the files and imports them into a new managed library.
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("exlibrust-gui-{name}-{}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).unwrap();
        }
        let sources = dir.join("sources");
        fs::create_dir_all(&sources).unwrap();
        write_epub(&sources.join("dune.epub"));
        write_cbz(&sources.join("saga.cbz"));
        let state = state_in(&dir.join("library"));
        state
            .library()
            .unwrap()
            .import(&[sources], &state.import, &|_| {})
            .unwrap();
        let books = state
            .library()
            .unwrap()
            .books(&BookQuery::default())
            .unwrap();
        let find = |format| {
            books
                .iter()
                .find(|book| book.format == Some(format))
                .map(|book| book.id)
                .unwrap()
        };
        let (epub, comic) = (find(BookFormat::Epub), find(BookFormat::Cbz));
        Self {
            dir,
            state,
            epub,
            comic,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).unwrap();
    }
}

/// A state over a new managed library at `root`, offline.
pub fn state_in(root: &Path) -> AppState {
    let mut config = Config::new().unwrap();
    config.library_path = root.to_path_buf();
    config.library_mode = LibraryMode::Managed;
    config.online.offline = true;
    let client = HttpClient::new(
        HttpOptions {
            offline: true,
            ..HttpOptions::default()
        },
        None,
    )
    .unwrap();
    AppState::new(config, Some(Online::new(client, ApiKeys::default()))).unwrap()
}

/// PNG bytes of a plain `width` × `height` image.
pub fn png(width: u32, height: u32) -> Vec<u8> {
    let mut data = Vec::new();
    image::RgbImage::from_pixel(width, height, image::Rgb([200, 30, 30]))
        .write_to(&mut Cursor::new(&mut data), image::ImageFormat::Png)
        .unwrap();
    data
}

fn write_epub(path: &Path) {
    write_zip(
        path,
        &[
            ("mimetype", b"application/epub+zip".as_slice()),
            ("META-INF/container.xml", CONTAINER.as_bytes()),
            ("OEBPS/content.opf", PACKAGE.as_bytes()),
            ("OEBPS/one.xhtml", CHAPTER_ONE.as_bytes()),
            ("OEBPS/two.xhtml", CHAPTER_TWO.as_bytes()),
            ("OEBPS/images/sand.png", &png(8, 6)),
            ("OEBPS/style.css", b"p { margin: 0 }".as_slice()),
        ],
    );
}

/// Pages: portrait, landscape, portrait, portrait.
fn write_cbz(path: &Path) {
    let info =
        "<ComicInfo><Series>Saga</Series><Number>1</Number><Writer>Someone</Writer></ComicInfo>";
    write_zip(
        path,
        &[
            ("01.png", &png(30, 45)),
            ("02.png", &png(60, 30)),
            ("03.png", &png(30, 45)),
            ("04.png", &png(30, 45)),
            ("ComicInfo.xml", info.as_bytes()),
        ],
    );
}

/// A stored zip archive of `entries` at `path`.
pub fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, content) in entries {
        zip.start_file(*name, options).unwrap();
        zip.write_all(content).unwrap();
    }
    zip.finish().unwrap();
}
