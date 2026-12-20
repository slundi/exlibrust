//! EPUB rebuilt for a reader: images re-encoded in their own format (so no
//! reference changes), optionally every image but the cover removed along
//! with its manifest item and `<img>` / SVG `<image>` elements.

use std::{
    collections::HashSet,
    io::{Seek, Write},
    path::Path,
};

use quick_xml::{
    Reader, Writer,
    events::{BytesStart, Event},
};
use rayon::prelude::*;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use super::{
    Preparation, choose,
    image::{process, sniff},
};
use crate::{BookFormat, EpubRecord, Error, Limits, Result, archive::Archive};

const MIMETYPE: &str = "mimetype";
/// Entries processed together (bounds memory for large books).
const BATCH: usize = 16;

/// Container layout taken from the package document.
struct Layout {
    /// Entry name of the OPF.
    package: String,
    /// XHTML documents (entry names).
    documents: HashSet<String>,
    /// Images (entry names).
    images: HashSet<String>,
    /// Cover image (entry name).
    cover: Option<String>,
}

fn layout(source: &Path, limits: Limits) -> Result<Layout> {
    let record = EpubRecord::open_with_limits(source, limits)?;
    let epub = record.epub();
    let entry_name = |href: rbook::ebook::element::Href<'_>| {
        href.path().decode().trim_start_matches('/').to_owned()
    };
    let manifest = epub.manifest();
    let mut documents = HashSet::new();
    let mut images = HashSet::new();
    for entry in manifest.iter() {
        let media_type = entry.media_type();
        if media_type.starts_with("image/") {
            images.insert(entry_name(entry.href()));
        } else if media_type == "application/xhtml+xml" || media_type == "text/html" {
            documents.insert(entry_name(entry.href()));
        }
    }
    Ok(Layout {
        package: entry_name(epub.package().location()),
        documents,
        images,
        cover: manifest.cover_image().map(|cover| entry_name(cover.href())),
    })
}

/// Images that "remove images" drops: all but the cover.
pub(super) fn removable_images(source: &Path, limits: Limits) -> Result<HashSet<String>> {
    let layout = layout(source, limits)?;
    Ok(layout
        .images
        .into_iter()
        .filter(|image| Some(image) != layout.cover.as_ref())
        .collect())
}

pub(super) fn rewrite<W: Write + Seek>(
    source: &Path,
    preparation: &Preparation,
    limits: Limits,
    output: W,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<W> {
    let layout = layout(source, limits)?;
    let removed: HashSet<String> = if preparation.remove_images {
        layout
            .images
            .iter()
            .filter(|image| Some(*image) != layout.cover.as_ref())
            .cloned()
            .collect()
    } else {
        HashSet::new()
    };
    let mut archive = Archive::open(source, BookFormat::Epub, limits)?;
    let names: Vec<String> = archive
        .entries()
        .iter()
        .map(|entry| entry.name.clone())
        .filter(|name| name != MIMETYPE && !removed.contains(name))
        .collect();
    let total = names.len() as u64;

    let mut zip = ZipWriter::new(output);
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let zip_error = |error: zip::result::ZipError| Error::malformed(source, error);
    // The OCF spec: `mimetype` first, stored, no extra field.
    zip.start_file(MIMETYPE, stored).map_err(zip_error)?;
    zip.write_all(b"application/epub+zip")?;

    let mut done = 0;
    for batch in names.chunks(BATCH) {
        let mut contents = Vec::with_capacity(batch.len());
        for name in batch {
            contents.push((name.as_str(), archive.read_entry(name)?));
        }
        let prepared: Vec<(&str, Vec<u8>, bool)> = contents
            .into_par_iter()
            .map(|(name, data)| {
                if layout.images.contains(name) {
                    (name, prepare_image(data, preparation), true)
                } else if !removed.is_empty() && name == layout.package {
                    (
                        name,
                        rewritten(name, data, |data| strip_manifest(data, name, &removed)),
                        false,
                    )
                } else if !removed.is_empty() && layout.documents.contains(name) {
                    (
                        name,
                        rewritten(name, data, |data| strip_images(data, name, &removed)),
                        false,
                    )
                } else {
                    (name, data, false)
                }
            })
            .collect();
        for (name, data, image) in prepared {
            zip.start_file(name, if image { stored } else { deflated })
                .map_err(zip_error)?;
            zip.write_all(&data)?;
            done += 1;
            progress(done, total);
        }
    }
    zip.finish().map_err(zip_error)
}

fn prepare_image(data: Vec<u8>, preparation: &Preparation) -> Vec<u8> {
    let Some(settings) = preparation.images else {
        return data;
    };
    let Some(format) = sniff(&data) else {
        return data;
    };
    match process(&data, format, settings) {
        Ok(processed) => choose(&data, Some(&processed)).to_vec(),
        Err(error) => {
            log::warn!("image kept as is: {error}");
            data
        }
    }
}

/// Rewritten markup, or why it could not be parsed.
type XmlResult = std::result::Result<Vec<u8>, String>;

/// `edit(data)`, or `data` unchanged when the markup cannot be parsed.
fn rewritten(name: &str, data: Vec<u8>, edit: impl Fn(&[u8]) -> XmlResult) -> Vec<u8> {
    match edit(&data) {
        Ok(edited) => edited,
        Err(error) => {
            log::warn!("{name} kept as is: {error}");
            data
        }
    }
}

/// Removes manifest `<item>`s pointing to removed files.
fn strip_manifest(data: &[u8], package: &str, removed: &HashSet<String>) -> XmlResult {
    filter_elements(data, |element| {
        local_name(element) == "item"
            && attribute(element, &["href"])
                .and_then(|href| resolve(package, &href))
                .is_some_and(|target| removed.contains(&target))
    })
}

/// Removes `<img>` and SVG `<image>` elements showing removed files.
fn strip_images(data: &[u8], document: &str, removed: &HashSet<String>) -> XmlResult {
    filter_elements(data, |element| {
        matches!(local_name(element).as_str(), "img" | "image")
            && attribute(element, &["src", "href", "xlink:href"])
                .and_then(|source| resolve(document, &source))
                .is_some_and(|target| removed.contains(&target))
    })
}

/// Copies the XML, leaving out the elements (and their content) for which
/// `drop` is true.
fn filter_elements(data: &[u8], drop: impl Fn(&BytesStart<'_>) -> bool) -> XmlResult {
    let mut reader = Reader::from_reader(data);
    let mut writer = Writer::new(Vec::with_capacity(data.len()));
    let mut skipping = 0usize;
    loop {
        let event = reader.read_event().map_err(|error| error.to_string())?;
        match &event {
            Event::Eof => break,
            Event::Start(_) if skipping > 0 => skipping += 1,
            Event::End(_) if skipping > 0 => skipping -= 1,
            _ if skipping > 0 => {}
            Event::Start(element) if drop(element) => skipping = 1,
            Event::Empty(element) if drop(element) => {}
            _ => writer
                .write_event(event)
                .map_err(|error| error.to_string())?,
        }
    }
    Ok(writer.into_inner())
}

fn local_name(element: &BytesStart<'_>) -> String {
    element.local_name().as_ref().to_ascii_lowercase()
}

/// First of `names` present on the element, unescaped.
fn attribute(element: &BytesStart<'_>, names: &[&str]) -> Option<String> {
    element
        .attributes()
        .flatten()
        .find(|attribute| {
            let key = attribute.key.as_ref().to_ascii_lowercase();
            names.contains(&key.as_str())
        })
        .and_then(|attribute| {
            attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(|value| value.into_owned())
        })
}

/// Entry name targeted by `reference` from the entry `base`; `None` for
/// external URLs and empty references.
pub(super) fn resolve(base: &str, reference: &str) -> Option<String> {
    let reference = reference.trim();
    let path = reference.split(['#', '?']).next().unwrap_or_default();
    if path.is_empty() {
        return None;
    }
    if let Some((scheme, _)) = path.split_once(':')
        && !scheme.contains('/')
    {
        return None;
    }
    let decoded = percent_decode(path);
    let joined = match decoded.strip_prefix('/') {
        Some(absolute) => absolute.to_owned(),
        None => match base.rsplit_once('/') {
            Some((folder, _)) => format!("{folder}/{decoded}"),
            None => decoded,
        },
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let value = (bytes[index] == b'%')
            .then(|| bytes.get(index + 1..index + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        match value {
            Some(value) => {
                decoded.push(value);
                index += 3;
            }
            None => {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_relative_absolute_and_external() {
        assert_eq!(
            resolve("OEBPS/text/c1.xhtml", "../images/a%20b.png#x").as_deref(),
            Some("OEBPS/images/a b.png")
        );
        assert_eq!(
            resolve("OEBPS/content.opf", "./img/c.jpg").as_deref(),
            Some("OEBPS/img/c.jpg")
        );
        assert_eq!(
            resolve("c1.xhtml", "/root.png").as_deref(),
            Some("root.png")
        );
        assert_eq!(resolve("c1.xhtml", "pic.png").as_deref(), Some("pic.png"));
        assert_eq!(resolve("a/c1.xhtml", "https://example.org/x.png"), None);
        assert_eq!(resolve("a/c1.xhtml", "data:image/png;base64,AAA"), None);
        assert_eq!(resolve("a/c1.xhtml", "#top"), None);
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%e2%82%ac"), "€");
    }

    #[test]
    fn test_strip_images_keeps_everything_else() {
        let removed = HashSet::from(["OEBPS/images/a.png".to_owned()]);
        let xhtml = br#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><body><p>Hi &amp; <img src="../images/a.png" alt="a"/><img src="../images/cover.png"/></p><svg xmlns:xlink="http://www.w3.org/1999/xlink"><image xlink:href="../images/a.png"></image></svg><!-- c --></body></html>"#;
        let edited =
            String::from_utf8(strip_images(xhtml, "OEBPS/text/c.xhtml", &removed).unwrap())
                .unwrap();
        assert_eq!(
            edited,
            r#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><body><p>Hi &amp; <img src="../images/cover.png"/></p><svg xmlns:xlink="http://www.w3.org/1999/xlink"></svg><!-- c --></body></html>"#
        );
        let opf = br#"<package><manifest><item id="a" href="images/a.png" media-type="image/png"/><item id="c" href="text/c.xhtml"/></manifest></package>"#;
        let edited =
            String::from_utf8(strip_manifest(opf, "OEBPS/content.opf", &removed).unwrap()).unwrap();
        assert_eq!(
            edited,
            r#"<package><manifest><item id="c" href="text/c.xhtml"/></manifest></package>"#
        );
        assert!(filter_elements(b"<a></b>", |_| false).is_err());
        assert_eq!(
            rewritten("x", b"<a></b>".to_vec(), |data| filter_elements(
                data,
                |_| false
            )),
            b"<a></b>"
        );
    }
}
