//! Fixture builders shared by integration tests and benchmarks: tiny EPUB,
//! CBZ, CB7 and CBR files written on the fly instead of committed binaries.
#![allow(dead_code)] // each test binary uses a different subset

use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

/// A temporary directory removed on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "exlibrust-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ignored = fs::remove_dir_all(&self.0);
    }
}

/// Fake image bytes: nothing decodes images in the format layer.
pub fn image(label: &str) -> Vec<u8> {
    format!("IMAGE:{label}").into_bytes()
}

pub fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        let method = if *name == "mimetype" {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        writer
            .start_file(
                *name,
                SimpleFileOptions::default().compression_method(method),
            )
            .unwrap();
        writer.write_all(data).unwrap();
    }
    fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
}

pub fn write_cb7(path: &Path, entries: &[(&str, &[u8])]) {
    let mut writer = sevenz_rust2::ArchiveWriter::create(path).unwrap();
    for (name, data) in entries {
        writer
            .push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(*data))
            .unwrap();
    }
    writer.finish().unwrap();
}

/// Writes a RAR 4 archive with uncompressed ("stored") entries. No RAR
/// encoder exists in Rust and `rar` is proprietary, but the stored format is
/// simple: marker, main header, one header + raw data per file, end marker.
pub fn write_cbr(path: &Path, entries: &[(&str, &[u8])]) {
    let mut out = b"Rar!\x1a\x07\x00".to_vec();
    // Main archive header: type 0x73, no flags, size 13, reserved fields.
    let mut main = vec![0x73];
    main.extend(0_u16.to_le_bytes());
    main.extend(13_u16.to_le_bytes());
    main.extend([0_u8; 6]);
    push_rar_block(&mut out, &main);
    for (name, data) in entries {
        let size = u32::try_from(data.len()).unwrap();
        let mut header = vec![0x74]; // file header
        header.extend(0x8000_u16.to_le_bytes()); // LONG_BLOCK: data follows
        header.extend((32 + u16::try_from(name.len()).unwrap()).to_le_bytes());
        header.extend(size.to_le_bytes()); // packed size
        header.extend(size.to_le_bytes()); // unpacked size
        header.push(3); // host OS: Unix
        header.extend(crc32(data).to_le_bytes());
        header.extend(0x5A8E_3100_u32.to_le_bytes()); // DOS timestamp
        header.push(29); // version needed: 2.9
        header.push(0x30); // method: store
        header.extend(u16::try_from(name.len()).unwrap().to_le_bytes());
        header.extend(0o100_644_u32.to_le_bytes()); // Unix mode
        header.extend(name.as_bytes());
        push_rar_block(&mut out, &header);
        out.extend_from_slice(data);
    }
    out.extend([0xC4, 0x3D, 0x7B, 0x00, 0x40, 0x07, 0x00]); // end of archive
    fs::write(path, out).unwrap();
}

/// Prefixes a RAR 4 block with the low 16 bits of its CRC-32.
fn push_rar_block(out: &mut Vec<u8>, block: &[u8]) {
    out.extend(u16::try_from(crc32(block) & 0xFFFF).unwrap().to_le_bytes());
    out.extend_from_slice(block);
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

pub const CONTAINER_XML: &str = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"#;

const CHAPTER: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml"><head><title>1</title></head>
<body><p>Hello</p></body></html>"#;

/// Builds an OPF package from the `<metadata>` body and extra manifest items.
pub fn opf(version: &str, metadata: &str, manifest: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="{version}" unique-identifier="uid">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf">
    {metadata}
  </metadata>
  <manifest>
    <item id="chapter" href="chapter.xhtml" media-type="application/xhtml+xml"/>
    {manifest}
  </manifest>
  <spine><itemref idref="chapter"/></spine>
</package>"#
    )
}

/// Writes an EPUB with the given OPF and extra `OEBPS/` files.
pub fn write_epub(path: &Path, opf: &str, files: &[(&str, &[u8])]) {
    let mut entries: Vec<(String, Vec<u8>)> = vec![
        ("mimetype".into(), b"application/epub+zip".to_vec()),
        (
            "META-INF/container.xml".into(),
            CONTAINER_XML.as_bytes().to_vec(),
        ),
        ("OEBPS/content.opf".into(), opf.as_bytes().to_vec()),
        ("OEBPS/chapter.xhtml".into(), CHAPTER.as_bytes().to_vec()),
    ];
    entries.extend(
        files
            .iter()
            .map(|(name, data)| (format!("OEBPS/{name}"), data.to_vec())),
    );
    let borrowed: Vec<(&str, &[u8])> = entries
        .iter()
        .map(|(name, data)| (name.as_str(), data.as_slice()))
        .collect();
    write_zip(path, &borrowed);
}

/// A typical EPUB 3 with every metadata field set and a declared cover.
pub fn write_full_epub3(path: &Path) {
    let metadata = r##"
    <dc:identifier id="uid">urn:uuid:7c5e0d4a-1111-2222-3333-444455556666</dc:identifier>
    <dc:identifier>urn:isbn:978-0-441-01359-3</dc:identifier>
    <dc:title>Dune</dc:title>
    <dc:creator id="author">Frank Herbert</dc:creator>
    <meta refines="#author" property="role" scheme="marc:relators">aut</meta>
    <dc:creator id="illustrator">John Schoenherr</dc:creator>
    <meta refines="#illustrator" property="role" scheme="marc:relators">ill</meta>
    <dc:description>A desert planet.</dc:description>
    <dc:language>en</dc:language>
    <dc:publisher>Ace</dc:publisher>
    <dc:subject>Science Fiction</dc:subject>
    <dc:subject>Classic</dc:subject>
    <meta property="belongs-to-collection" id="series">Dune Chronicles</meta>
    <meta refines="#series" property="collection-type">series</meta>
    <meta refines="#series" property="group-position">1</meta>
    <meta property="dcterms:modified">2024-01-01T00:00:00Z</meta>"##;
    let manifest = r#"
    <item id="other" href="images/other.png" media-type="image/png"/>
    <item id="cover" href="images/cover.jpg" media-type="image/jpeg" properties="cover-image"/>"#;
    write_epub(
        path,
        &opf("3.0", metadata, manifest),
        &[
            ("images/other.png", &image("other")),
            ("images/cover.jpg", &image("cover")),
        ],
    );
}

/// A real PNG (solid colour), for code that decodes covers.
pub fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        width,
        height,
        image::Rgb([200, 30, 30]),
    ))
    .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
    .unwrap();
    bytes
}

/// An EPUB 3 with the given title, author, optional ISBN and a real PNG cover.
pub fn write_simple_epub(path: &Path, title: &str, author: &str, isbn: Option<&str>) {
    let identifier = isbn.map_or_else(String::new, |isbn| {
        format!("<dc:identifier>urn:isbn:{isbn}</dc:identifier>")
    });
    let metadata = format!(
        r#"<dc:identifier id="uid">urn:uuid:{title}</dc:identifier>{identifier}
        <dc:title>{title}</dc:title><dc:creator>{author}</dc:creator><dc:language>en</dc:language>"#
    );
    let manifest =
        r#"<item id="cover" href="cover.png" media-type="image/png" properties="cover-image"/>"#;
    write_epub(
        path,
        &opf("3.0", &metadata, manifest),
        &[("cover.png", &png(60, 90))],
    );
}

const READING_NAV: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
<head><title>Contents</title></head><body>
<nav epub:type="toc"><ol>
  <li><a href="text/c1.xhtml">Chapter One</a>
    <ol><li><a href="text/c1.xhtml#scene2">Scene  two</a></li></ol></li>
  <li><a href="text/c2.xhtml">Chapter Two</a></li>
</ol></nav></body></html>"#;

const READING_NCX: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1">
<head><meta name="dtb:uid" content="reading"/></head>
<docTitle><text>Reading</text></docTitle>
<navMap>
  <navPoint id="n1" playOrder="1"><navLabel><text>Chapter One</text></navLabel>
    <content src="text/c1.xhtml"/>
    <navPoint id="n2" playOrder="2"><navLabel><text>Scene two</text></navLabel>
      <content src="text/c1.xhtml#scene2"/></navPoint>
  </navPoint>
  <navPoint id="n3" playOrder="3"><navLabel><text>Chapter Two</text></navLabel>
    <content src="text/c2.xhtml"/></navPoint>
</navMap></ncx>"#;

const READING_C1: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE html>
<html xmlns="http://www.w3.org/1999/xhtml"><head><title>One</title></head>
<body>
<h1>Chapter One</h1>
<p>It was a <em>quiet</em> morning at the café&nbsp;Flore.</p>
<p><img src="../images/pic.png" alt="A picture"/></p>
<h2 id="scene2">Scene two</h2>
<p>See <a href="c2.xhtml#end">the end</a>.</p>
</body></html>"#;

const READING_NOTES: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Notes</title></head>
<body><p>Non-linear notes.</p></body></html>"#;

const READING_C2: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Two</title></head>
<body><h1>Chapter Two</h1><p>Another cafe, later.</p><p id="end">The end.</p></body></html>"#;

/// A two-chapter book (plus a non-linear notes page) with a table of
/// contents (EPUB 3 nav, or EPUB 2 NCX when `ncx`), an image and links.
/// Returns the PNG bytes of the image.
pub fn write_reading_epub(path: &Path, ncx: bool) -> Vec<u8> {
    let picture = png(16, 24);
    let (version, toc_item, spine_toc) = if ncx {
        (
            "2.0",
            r#"<item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>"#,
            r#" toc="ncx""#,
        )
    } else {
        (
            "3.0",
            r#"<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#,
            "",
        )
    };
    let package = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="{version}" unique-identifier="uid">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="uid">urn:uuid:reading</dc:identifier>
    <dc:title>Reading</dc:title><dc:language>en</dc:language>
  </metadata>
  <manifest>
    {toc_item}
    <item id="c1" href="text/c1.xhtml" media-type="application/xhtml+xml"/>
    <item id="notes" href="text/notes.xhtml" media-type="application/xhtml+xml"/>
    <item id="c2" href="text/c2.xhtml" media-type="application/xhtml+xml"/>
    <item id="pic" href="images/pic.png" media-type="image/png"/>
  </manifest>
  <spine{spine_toc}>
    <itemref idref="c1"/><itemref idref="notes" linear="no"/><itemref idref="c2"/>
  </spine>
</package>"#
    );
    write_epub(
        path,
        &package,
        &[
            ("nav.xhtml", READING_NAV.as_bytes()),
            ("toc.ncx", READING_NCX.as_bytes()),
            ("text/c1.xhtml", READING_C1.as_bytes()),
            ("text/notes.xhtml", READING_NOTES.as_bytes()),
            ("text/c2.xhtml", READING_C2.as_bytes()),
            ("images/pic.png", &picture),
        ],
    );
    picture
}

/// A colourful, grainy PNG: it compresses like a scan or a photo, unlike the
/// flat `png`.
pub fn gradient_png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut state: u32 = 0x9E37_79B9;
    image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, height, |column, row| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let grain = state.to_le_bytes();
        let red = u8::try_from(column * 191 / width).unwrap() + grain[0] % 64;
        let green = u8::try_from(row * 191 / height).unwrap() + grain[1] % 64;
        image::Rgb([red, green, grain[2]])
    }))
    .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
    .unwrap();
    bytes
}

const ILLUSTRATED_CHAPTER: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:xlink="http://www.w3.org/1999/xlink"><head><title>One</title></head>
<body><p>Text &amp; more.</p><img src="images/plate%201.png" alt="plate"/>
<svg><image xlink:href="images/plate2.png"/></svg><img src="images/cover.png" alt="cover"/></body></html>"#;

/// An EPUB 3 by "Ann Author" titled "Illustrated" with a declared cover and
/// two large colour plates referenced from its chapter (one with a space in
/// its name).
pub fn write_illustrated_epub(path: &Path) {
    let manifest = r#"
    <item id="c1" href="text.xhtml" media-type="application/xhtml+xml"/>
    <item id="cover" href="images/cover.png" media-type="image/png" properties="cover-image"/>
    <item id="p1" href="images/plate%201.png" media-type="image/png"/>
    <item id="p2" href="images/plate2.png" media-type="image/png"/>"#;
    let package = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="uid">urn:uuid:illustrated</dc:identifier>
    <dc:title>Illustrated</dc:title><dc:creator>Ann Author</dc:creator><dc:language>en</dc:language>
  </metadata>
  <manifest>{manifest}</manifest>
  <spine><itemref idref="c1"/></spine>
</package>"#
    );
    write_epub(
        path,
        &package,
        &[
            ("text.xhtml", ILLUSTRATED_CHAPTER.as_bytes()),
            ("images/cover.png", &gradient_png(1200, 1800)),
            ("images/plate 1.png", &gradient_png(1100, 800)),
            ("images/plate2.png", &gradient_png(400, 300)),
        ],
    );
}
