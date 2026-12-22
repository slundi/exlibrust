//! Helpers shared by the providers: JSON decoding, text clean-up, error
//! details from the answers, cover downloads.

use serde::de::DeserializeOwned;

use crate::{
    Cover, Error, HttpClient, Result,
    http::{HttpRequest, HttpResponse, Service},
};

/// Candidates asked from a provider per search.
pub(super) const LIMIT: usize = 10;

/// Most tags taken from one candidate (OpenLibrary lists dozens of subjects).
pub(super) const MAX_TAGS: usize = 10;

/// Decodes a JSON answer.
pub(super) fn decode<T: DeserializeOwned>(provider: &'static str, body: &[u8]) -> Result<T> {
    serde_json::from_slice(body).map_err(|error| Error::Provider {
        provider,
        message: format!("unexpected answer: {error}"),
    })
}

/// The response when its status is 2xx; otherwise an [`Error::Http`] whose
/// message adds what the provider said, as `detail` reads it from the body
/// (e.g. "Invalid API Key").
pub(super) fn check(
    provider: &'static str,
    response: HttpResponse,
    detail: impl FnOnce(&[u8]) -> Option<String>,
) -> Result<HttpResponse> {
    if response.is_success() {
        return Ok(response);
    }
    let status = response.status;
    let said = detail(&response.body).and_then(clean);
    match response.require_success(provider) {
        Err(Error::Http { message, .. }) => Err(Error::Http {
            provider,
            status: Some(status),
            message: match said {
                Some(said) => format!("{message}: {said}"),
                None => message,
            },
        }),
        other => other,
    }
}

/// `value` trimmed, `None` when empty.
pub(super) fn clean(value: impl AsRef<str>) -> Option<String> {
    let value = value.as_ref().trim();
    (!value.is_empty()).then(|| value.to_owned())
}

/// The first value of `values` that is not blank, trimmed.
pub(super) fn first_clean<I>(values: I) -> Option<String>
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    values.into_iter().find_map(clean)
}

/// Trimmed, non-blank values without repeats (ignoring case), at most
/// `max`, in their first order.
pub(super) fn distinct<I>(values: I, max: usize) -> Vec<String>
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    let mut kept: Vec<String> = Vec::new();
    for value in values.into_iter().filter_map(clean) {
        if kept.len() == max {
            break;
        }
        if !kept
            .iter()
            .any(|seen| seen.to_lowercase() == value.to_lowercase())
        {
            kept.push(value);
        }
    }
    kept
}

/// A position in a series: `1`, `2.5`; `None` for ranges or words.
pub(super) fn series_index(text: &str) -> Option<f32> {
    text.trim()
        .parse::<f32>()
        .ok()
        .filter(|index| index.is_finite() && *index >= 0.0)
}

/// Downloads the cover at `url` (taken from a provider answer). A 404 is no
/// cover; anything but an image is an error.
pub(super) async fn download_cover(
    client: &HttpClient,
    service: Service,
    url: &str,
) -> Result<Option<Cover>> {
    let response = client.send(&HttpRequest::get(service, url)?).await?;
    if response.status == 404 {
        return Ok(None);
    }
    let response = response.require_success(service.name)?;
    let format = image::guess_format(&response.body).map_err(|_| Error::Provider {
        provider: service.name,
        message: "the cover is not an image".to_owned(),
    })?;
    Ok(Some(Cover {
        media_type: format.to_mime_type().to_owned(),
        data: response.body,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::Origin;

    #[test]
    fn test_decode_reports_the_provider_and_the_cause() {
        let decoded: Vec<u8> = decode("jikan", b"[1, 2]").unwrap();
        assert_eq!(decoded, [1, 2]);
        match decode::<Vec<u8>>("jikan", b"<html>") {
            Err(Error::Provider { provider, message }) => {
                assert_eq!(provider, "jikan");
                assert!(message.starts_with("unexpected answer: "), "{message}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn test_check_adds_what_the_provider_said() {
        let response = |status: u16, body: &str| HttpResponse {
            status,
            body: body.as_bytes().to_vec(),
            origin: Origin::Network,
        };
        assert!(check("comicvine", response(200, ""), |_| None).is_ok());
        match check("comicvine", response(401, "Invalid API Key"), |body| {
            Some(String::from_utf8_lossy(body).into_owned())
        }) {
            Err(Error::Http {
                provider: "comicvine",
                status: Some(401),
                message,
            }) => assert_eq!(message, "HTTP 401 Unauthorized: Invalid API Key"),
            other => panic!("{other:?}"),
        }
        match check("comicvine", response(404, " "), |_| Some(" ".into())) {
            Err(Error::Http { message, .. }) => assert_eq!(message, "HTTP 404 Not Found"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn test_clean_trims_and_drops_blank_values() {
        assert_eq!(clean("  Dune "), Some("Dune".into()));
        assert_eq!(clean(" \n "), None);
        assert_eq!(first_clean(["", "  ", " b "]), Some("b".into()));
        assert_eq!(first_clean(Vec::<String>::new()), None);
    }

    #[test]
    fn test_distinct_drops_repeats_and_caps() {
        assert_eq!(
            distinct(["Fiction", " fiction", "", "Drama", "Horror"], 2),
            ["Fiction", "Drama"]
        );
        assert!(distinct(["a"], 0).is_empty());
    }

    #[test]
    fn test_series_index_reads_numbers_only() {
        assert_eq!(series_index("1"), Some(1.0));
        assert_eq!(series_index(" 2.5 "), Some(2.5));
        for text in ["1-3", "one", "", "-1", "NaN", "inf"] {
            assert_eq!(series_index(text), None, "{text:?}");
        }
    }
}
