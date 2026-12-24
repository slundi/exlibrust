//! The `exlibrust:` URI scheme: binary content for the webview without
//! base64 over IPC. `exlibrust://localhost/…` on Linux and macOS,
//! `http://exlibrust.localhost/…` on Windows:
//!
//! - `cover/<book>`: the cover thumbnail of a catalogued book;
//! - `page/<book>/<n>`: page `n` of the comic open in the reader (typed by
//!   its bytes, converted to PNG when the webviews cannot show its format);
//! - `page-thumbnail/<book>/<n>`: a small JPEG of that page (page strip);
//! - `epub/<book><href>`: a resource (image, style sheet, font) of the EPUB
//!   open in the reader, by the root-relative href its chapters use
//!   (`/OEBPS/images/a.png`);
//! - `candidate-cover/<n>`: the cover of candidate `n` of the last metadata
//!   search;
//! - `book-image/<book>/<name>`: a small JPEG of an image of a book's EPUB,
//!   by its entry name (the image checklist of the send dialog).
//!
//! Only catalogued books are served, and entry names are only used as
//! lookup keys inside the open archive, never as file system paths.

use std::{borrow::Cow, fs};

use anyhow::{Context, Result};
use exlibrust_core::BookId;
use tauri::{
    Builder, Manager, Runtime,
    http::{Method, Request, Response, StatusCode, header},
};

use crate::{
    commands::{devices, metadata, reader},
    error::{CommandError, ErrorKind, reject},
    pages,
    state::{AppState, blocking},
};

/// Name of the scheme.
pub const SCHEME: &str = "exlibrust";

/// Policy of every served resource: book content is untrusted, so a
/// document loaded from the scheme runs no script, submits no form and
/// loads nothing from outside the scheme.
const RESOURCE_POLICY: &str = "default-src 'none'; img-src exlibrust: http://exlibrust.localhost; style-src exlibrust: http://exlibrust.localhost 'unsafe-inline'; font-src exlibrust: http://exlibrust.localhost; sandbox";

/// An answer: content type and bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    /// MIME type.
    pub media_type: Cow<'static, str>,
    /// Bytes.
    pub data: Vec<u8>,
}

/// Registers the scheme on `builder`; requests are answered from tasks, so
/// the webview never waits on the disk or the network.
pub fn register<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder.register_asynchronous_uri_scheme_protocol(SCHEME, |context, request, responder| {
        let app = context.app_handle().clone();
        tauri::async_runtime::spawn(async move {
            let response = match app.try_state::<AppState>() {
                Some(state) => answer(state.inner(), &request).await,
                None => error_response(StatusCode::SERVICE_UNAVAILABLE, "starting"),
            };
            responder.respond(response);
        });
    })
}

/// The response to `request`.
pub async fn answer(state: &AppState, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    if request.method() != Method::GET {
        return error_response(StatusCode::METHOD_NOT_ALLOWED, "only GET is served");
    }
    match serve(state, request.uri().path()).await {
        Ok(content) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, content.media_type.as_ref())
            .header(header::CONTENT_SECURITY_POLICY, RESOURCE_POLICY)
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .header(header::CACHE_CONTROL, "no-cache")
            .body(content.data)
            .unwrap_or_else(|error| {
                log::error!("cannot build a response: {error}");
                Response::new(Vec::new())
            }),
        Err(error) => {
            let status = match error.kind {
                ErrorKind::NotFound | ErrorKind::Invalid => StatusCode::NOT_FOUND,
                ErrorKind::Unavailable => StatusCode::CONFLICT,
                ErrorKind::Online => StatusCode::BAD_GATEWAY,
                ErrorKind::DeviceFull | ErrorKind::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            };
            error_response(status, &error.message)
        }
    }
}

fn error_response(status: StatusCode, message: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(message.as_bytes().to_vec())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

/// The content at `path` (the URL path, percent-encoded).
pub async fn serve(state: &AppState, path: &str) -> Result<Content, CommandError> {
    // Decoded first: the front-end's `convertFileSrc` encodes the slashes.
    let decoded = percent_decode(path);
    let segments: Vec<&str> = decoded.trim_start_matches('/').split('/').collect();
    let not_found = || reject(ErrorKind::NotFound, format!("nothing at {path}"));
    let number = |text: &str| text.parse::<usize>().map_err(|_| not_found());
    let book = |text: &str| text.parse::<i64>().map(BookId).map_err(|_| not_found());
    match segments.as_slice() {
        ["cover", id] => {
            let id = book(id)?;
            let state = state.clone();
            blocking(move || cover(&state, id)).await
        }
        ["page", id, page] => {
            let (id, page) = (book(id)?, number(page)?);
            let state = state.clone();
            blocking(move || pages::page(&state, id, page)).await
        }
        ["page-thumbnail", id, page] => {
            let (id, page) = (book(id)?, number(page)?);
            let state = state.clone();
            blocking(move || pages::thumbnail(&state, id, page)).await
        }
        ["epub", id, rest @ ..] if !rest.is_empty() => {
            let id = book(id)?;
            // Chapter hrefs are root-relative ("/OEBPS/…"): the URL is
            // `epub/<book>` followed by the href.
            let href = format!("/{}", rest.join("/"));
            let state = state.clone();
            blocking(move || {
                let data = reader::epub(&state, id)?.read_resource(&href)?;
                Ok(Content {
                    media_type: Cow::Borrowed(media_type(&href)),
                    data,
                })
            })
            .await
        }
        ["book-image", id, rest @ ..] if !rest.is_empty() => {
            let id = book(id)?;
            let name = rest.join("/");
            let state = state.clone();
            blocking(move || {
                Ok(Content {
                    media_type: Cow::Borrowed("image/jpeg"),
                    data: devices::image_thumbnail(&state, id, &name)?,
                })
            })
            .await
        }
        ["candidate-cover", index] => {
            let index = number(index)?;
            let cover = metadata::candidate_cover(state, index)
                .await?
                .ok_or_else(|| reject(ErrorKind::NotFound, "this candidate has no cover"))?;
            Ok(Content {
                media_type: Cow::Owned(cover.media_type),
                data: cover.data,
            })
        }
        _ => Err(not_found().into()),
    }
}

/// The cover thumbnail of a catalogued book.
fn cover(state: &AppState, id: BookId) -> Result<Content> {
    let path = state
        .library()?
        .cover_path(id)?
        .ok_or_else(|| reject(ErrorKind::NotFound, format!("book {id} has no cover")))?;
    let data = fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
    Ok(Content {
        media_type: Cow::Borrowed("image/jpeg"),
        data,
    })
}

/// MIME type of an EPUB resource, from its extension.
fn media_type(href: &str) -> &'static str {
    let extension = href
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "xhtml" | "xht" => "application/xhtml+xml",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// `%XX` escapes decoded (invalid ones kept as they are).
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut position = 0;
    while position < bytes.len() {
        let escape = (bytes[position] == b'%')
            .then(|| bytes.get(position + 1..position + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escape {
            Some(byte) => {
                decoded.push(byte);
                position += 3;
            }
            None => {
                decoded.push(bytes[position]);
                position += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::Fixture;

    fn get(state: &AppState, path: &str) -> Response<Vec<u8>> {
        let request = Request::builder()
            .uri(format!("exlibrust://localhost{path}"))
            .body(Vec::new())
            .unwrap();
        tauri::async_runtime::block_on(answer(state, &request))
    }

    #[test]
    fn test_covers_of_catalogued_books_only() {
        let fixture = Fixture::new("protocol-cover");
        let response = get(&fixture.state, &format!("/cover/{}", fixture.comic));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "image/jpeg");
        assert!(
            response.headers()[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap()
                .contains("sandbox")
        );
        assert!(response.body().starts_with(&[0xFF, 0xD8]));
        assert_eq!(
            get(&fixture.state, "/cover/999").status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            get(&fixture.state, "/cover/x").status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            get(&fixture.state, "/nothing").status(),
            StatusCode::NOT_FOUND
        );
    }

    #[test]
    fn test_pages_and_resources_of_the_open_book_only() {
        let fixture = Fixture::new("protocol-open");
        let page = format!("/page/{}/1", fixture.comic);
        assert_eq!(get(&fixture.state, &page).status(), StatusCode::CONFLICT);
        reader::open(&fixture.state, fixture.comic).unwrap();
        let response = get(&fixture.state, &page);
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "image/png");
        let out_of_range = format!("/page/{}/40", fixture.comic);
        assert_eq!(
            get(&fixture.state, &out_of_range).status(),
            StatusCode::NOT_FOUND
        );

        reader::open(&fixture.state, fixture.epub).unwrap();
        assert_eq!(get(&fixture.state, &page).status(), StatusCode::CONFLICT);
        let image = format!("/epub/{}/OEBPS/images/sand.png", fixture.epub);
        let response = get(&fixture.state, &image);
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "image/png");
        // As `convertFileSrc` writes it: every slash encoded.
        let encoded = format!("/epub%2F{}%2FOEBPS%2Fimages%2Fsand.png", fixture.epub);
        assert_eq!(get(&fixture.state, &encoded).status(), StatusCode::OK);
        let style = format!("/epub/{}/OEBPS/style%2Ecss", fixture.epub);
        assert_eq!(
            get(&fixture.state, &style).headers()[header::CONTENT_TYPE],
            "text/css"
        );
        for path in ["/OEBPS/missing.png", "/../../etc/passwd", "/"] {
            let url = format!("/epub/{}{path}", fixture.epub);
            assert_eq!(
                get(&fixture.state, &url).status(),
                StatusCode::NOT_FOUND,
                "{url}"
            );
        }
    }

    #[test]
    fn test_book_images_are_served_as_thumbnails() {
        let fixture = Fixture::new("protocol-book-image");
        // Encoded as `convertFileSrc` writes it, the book need not be open.
        let image = format!("/book-image%2F{}%2FOEBPS%2Fimages%2Fsand.png", fixture.epub);
        let response = get(&fixture.state, &image);
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "image/jpeg");
        assert!(response.body().starts_with(&[0xFF, 0xD8]));
        for path in [
            format!("/book-image/{}/OEBPS/missing.png", fixture.epub),
            format!("/book-image/{}/OEBPS/images/sand.png", fixture.comic),
            format!("/book-image/{}", fixture.epub),
        ] {
            assert_ne!(
                get(&fixture.state, &path).status(),
                StatusCode::OK,
                "{path}"
            );
        }
    }

    #[test]
    fn test_candidate_covers_need_a_search_and_methods_are_checked() {
        let fixture = Fixture::new("protocol-candidate");
        assert_eq!(
            get(&fixture.state, "/candidate-cover/0").status(),
            StatusCode::NOT_FOUND
        );
        let request = Request::builder()
            .method(Method::POST)
            .uri(format!("exlibrust://localhost/cover/{}", fixture.comic))
            .body(Vec::new())
            .unwrap();
        let response = tauri::async_runtime::block_on(answer(&fixture.state, &request));
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    }

    #[test]
    fn test_percent_decode_and_media_types() {
        assert_eq!(percent_decode("a%20b%2Fc"), "a b/c");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
        assert_eq!(percent_decode("caf%C3%A9"), "café");
        assert_eq!(media_type("Images/Cover.JPG"), "image/jpeg");
        assert_eq!(media_type("text/one.xhtml"), "application/xhtml+xml");
        assert_eq!(media_type("README"), "application/octet-stream");
    }
}
