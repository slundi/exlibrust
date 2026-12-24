//! Comic pages for the `exlibrust:` scheme: typed by their bytes (entry
//! names lie), converted to PNG when no supported webview shows their
//! format, and shrunk to thumbnails for the page strip (made once per page
//! and kept in the session).

use std::{borrow::Cow, io::Cursor, sync::Arc};

use anyhow::{Context, Result};
use exlibrust_core::{BookId, thumbnail_jpeg};
use image::ImageFormat;

use crate::{
    commands::reader,
    error::{ErrorKind, reject},
    protocol::Content,
    state::lock,
};

/// Height of page thumbnails in pixels (a strip about 120 pixels high on a
/// screen with twice as many pixels).
pub const THUMBNAIL_HEIGHT: u32 = 240;

/// Formats WebKitGTK, WebView2 and WKWebView all show.
fn shown_by_webviews(format: ImageFormat) -> bool {
    matches!(
        format,
        ImageFormat::Jpeg
            | ImageFormat::Png
            | ImageFormat::Gif
            | ImageFormat::WebP
            | ImageFormat::Bmp
    )
}

/// What to send for page bytes `data` whose entry name says `declared`: as
/// they are when every webview shows their format (or none can be read
/// from them), else a PNG copy when the `image` crate decodes them. AVIF is
/// sent as it is: WebKitGTK shows it when built with libavif, and decoding
/// it here would need a C library (dav1d).
pub fn convert(data: Vec<u8>, declared: &'static str) -> Content {
    let Ok(format) = image::guess_format(&data) else {
        return Content {
            media_type: Cow::Borrowed(declared),
            data,
        };
    };
    if !shown_by_webviews(format)
        && let Ok(png) = to_png(&data)
    {
        return Content {
            media_type: Cow::Borrowed("image/png"),
            data: png,
        };
    }
    Content {
        media_type: Cow::Borrowed(format.to_mime_type()),
        data,
    }
}

/// `data` decoded and encoded as PNG.
fn to_png(data: &[u8]) -> Result<Vec<u8>> {
    let picture = image::load_from_memory(data).context("cannot decode the page")?;
    let mut png = Vec::new();
    picture
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .context("cannot encode the page as PNG")?;
    Ok(png)
}

/// Page `page` of the open comic `id`.
pub fn page(state: &crate::state::AppState, id: BookId, page: usize) -> Result<Content> {
    let page = reader::comic(state, id)?.record.read_page(page)?;
    Ok(convert(page.data, page.media_type))
}

/// The thumbnail of page `page` of the open comic `id`.
pub fn thumbnail(state: &crate::state::AppState, id: BookId, page: usize) -> Result<Content> {
    let comic = reader::comic(state, id)?;
    let cached = lock(&comic.thumbnails)?.get(&page).cloned();
    let data = match cached {
        Some(data) => data,
        None => {
            let image = comic.record.read_page(page)?.data;
            let jpeg: Arc<[u8]> = thumbnail_jpeg(&image, THUMBNAIL_HEIGHT)
                .map_err(|error| reject(ErrorKind::Invalid, format!("page {}: {error}", page + 1)))?
                .into();
            lock(&comic.thumbnails)?.insert(page, Arc::clone(&jpeg));
            jpeg
        }
    };
    Ok(Content {
        media_type: Cow::Borrowed("image/jpeg"),
        data: data.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{error::CommandError, test_support::Fixture};

    fn png(width: u32, height: u32) -> Vec<u8> {
        crate::test_support::png(width, height)
    }

    #[test]
    fn test_convert_types_pages_by_their_bytes() {
        // A PNG named like a JPEG is sent as the PNG it is.
        let converted = convert(png(4, 6), "image/jpeg");
        assert_eq!(converted.media_type, "image/png");
        // Bytes no format matches keep the declared type.
        let unknown = convert(b"not an image".to_vec(), "image/avif");
        assert_eq!(unknown.media_type, "image/avif");
        assert_eq!(unknown.data, b"not an image");
    }

    #[test]
    fn test_only_formats_some_webview_misses_are_converted() {
        assert!(shown_by_webviews(ImageFormat::Jpeg));
        assert!(shown_by_webviews(ImageFormat::Bmp));
        assert!(!shown_by_webviews(ImageFormat::Avif));
        assert!(!shown_by_webviews(ImageFormat::Tiff));
        let decoded = image::load_from_memory(&to_png(&png(3, 5)).unwrap()).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (3, 5));
        assert!(to_png(b"nothing").is_err());
    }

    #[test]
    fn test_a_page_of_unknown_size_still_makes_a_spread() {
        let fixture = Fixture::new("pages-broken");
        let source = fixture.dir.join("broken.cbz");
        crate::test_support::write_zip(
            &source,
            &[
                ("01.png", &png(30, 45)),
                ("02.png", b"not a picture".as_slice()),
                ("03.png", &png(30, 45)),
            ],
        );
        let report = fixture
            .state
            .library()
            .unwrap()
            .import(&[source], &fixture.state.import, &|_| {})
            .unwrap();
        let id = report.added[0];
        reader::open(&fixture.state, id).unwrap();
        // Double pages: the cover alone, then pages 2 and 3 side by side.
        let spread = reader::spread(&fixture.state, id, 1, true, 0).unwrap();
        assert_eq!(spread.value.unwrap().pages, vec![1, 2]);
        // The broken page is sent as it is, under its declared type.
        assert_eq!(
            super::page(&fixture.state, id, 1).unwrap().media_type,
            "image/png"
        );
        assert!(thumbnail(&fixture.state, id, 1).is_err());
    }

    #[test]
    fn test_thumbnails_are_small_jpegs_made_once() {
        let fixture = Fixture::new("pages-thumbnails");
        let state = &fixture.state;
        assert!(thumbnail(state, fixture.comic, 0).is_err());
        reader::open(state, fixture.comic).unwrap();
        let first = thumbnail(state, fixture.comic, 1).unwrap();
        assert_eq!(first.media_type, "image/jpeg");
        assert!(image::load_from_memory(&first.data).is_ok());
        let comic = reader::comic(state, fixture.comic).unwrap();
        assert_eq!(lock(&comic.thumbnails).unwrap().len(), 1);
        assert_eq!(thumbnail(state, fixture.comic, 1).unwrap(), first);
        let page = super::page(state, fixture.comic, 0).unwrap();
        assert_eq!(page.media_type, "image/png");
        let missing = CommandError::from(thumbnail(state, fixture.comic, 40).unwrap_err());
        assert_eq!(missing.kind, ErrorKind::NotFound);
    }
}
