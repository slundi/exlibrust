//! Links of a book: where the `<a href>` of a chapter leads.

use crate::epub_content::Chapter;

/// Schemes handed to the desktop (browser, mail client). Others (`file:`,
/// `javascript:`, custom handlers) could run something on the reader's
/// computer from an untrusted book.
const WEB_SCHEMES: &[&str] = &["http", "https", "mailto"];

/// Where a link leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    /// A chapter of the book, at the element with the `id` `fragment` when
    /// there is one.
    Chapter {
        /// Index in [`EpubRecord::chapters`](crate::EpubRecord::chapters).
        index: usize,
        /// Element `id` (see [`Document::anchor`](crate::Document::anchor)).
        fragment: Option<String>,
    },
    /// A web page or an e-mail address (`http`, `https`, `mailto`).
    Web(String),
    /// Nowhere to go: a file of the book that is not a chapter, another
    /// scheme (`file:`, `javascript:`…) or an empty link.
    Other,
}

/// Where `href`, a link of chapter `current`, leads. `href` is as read by
/// [`EpubRecord::read_chapter`](crate::EpubRecord::read_chapter): an
/// external URL, a fragment of the same chapter (`#note`) or root-relative
/// (`/OEBPS/c2.xhtml#note`). Percent-encoding is ignored when comparing with
/// the chapter locations.
///
/// # Examples
///
/// ```
/// use exlibrust_core::{Chapter, LinkTarget, resolve_link};
///
/// let chapter = |href: &str| Chapter { href: href.into(), title: None, size: 0 };
/// let chapters = [chapter("/OEBPS/c1.xhtml"), chapter("/OEBPS/My%20notes.xhtml")];
/// assert_eq!(
///     resolve_link(&chapters, 0, "/OEBPS/My notes.xhtml#n3"),
///     LinkTarget::Chapter { index: 1, fragment: Some("n3".into()) }
/// );
/// assert_eq!(
///     resolve_link(&chapters, 1, "#top"),
///     LinkTarget::Chapter { index: 1, fragment: Some("top".into()) }
/// );
/// assert_eq!(
///     resolve_link(&chapters, 0, "https://example.org/"),
///     LinkTarget::Web("https://example.org/".into())
/// );
/// assert_eq!(resolve_link(&chapters, 0, "javascript:alert(1)"), LinkTarget::Other);
/// ```
pub fn resolve_link(chapters: &[Chapter], current: usize, href: &str) -> LinkTarget {
    let href = href.trim();
    if href.is_empty() || href.chars().any(char::is_control) {
        return LinkTarget::Other;
    }
    if let Some(scheme) = scheme(href) {
        let web = WEB_SCHEMES
            .iter()
            .any(|known| known.eq_ignore_ascii_case(scheme));
        return if web {
            LinkTarget::Web(href.to_owned())
        } else {
            LinkTarget::Other
        };
    }
    let (path, fragment) = href.split_once('#').unwrap_or((href, ""));
    let path = path.split('?').next().unwrap_or_default();
    let fragment = (!fragment.is_empty()).then(|| percent_decode(fragment));
    let index = if path.is_empty() {
        (current < chapters.len()).then_some(current)
    } else {
        let wanted = percent_decode(path);
        chapters
            .iter()
            .position(|chapter| percent_decode(&chapter.href) == wanted)
    };
    match index {
        Some(index) => LinkTarget::Chapter { index, fragment },
        None => LinkTarget::Other,
    }
}

/// URI scheme of `href` (`https` in `https://…`), if it has one.
fn scheme(href: &str) -> Option<&str> {
    let (scheme, _) = href.split_once(':')?;
    let mut characters = scheme.chars();
    let valid = characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && characters
            .all(|character| character.is_ascii_alphanumeric() || "+-.".contains(character));
    valid.then_some(scheme)
}

/// Decodes `%XX` escapes; malformed ones and invalid UTF-8 are kept as they
/// are (lossily).
pub(crate) fn percent_decode(text: &str) -> String {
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

    fn chapters() -> Vec<Chapter> {
        ["/OEBPS/text/c1.xhtml", "/OEBPS/text/notes%201.xhtml"]
            .into_iter()
            .map(|href| Chapter {
                href: href.to_owned(),
                title: None,
                size: 0,
            })
            .collect()
    }

    fn chapter(index: usize, fragment: Option<&str>) -> LinkTarget {
        LinkTarget::Chapter {
            index,
            fragment: fragment.map(str::to_owned),
        }
    }

    #[test]
    fn test_resolve_link_finds_chapters_and_fragments() {
        let chapters = chapters();
        let resolve = |current, href| resolve_link(&chapters, current, href);
        assert_eq!(resolve(1, "/OEBPS/text/c1.xhtml"), chapter(0, None));
        assert_eq!(
            resolve(0, "/OEBPS/text/notes 1.xhtml#n%C3%A9"),
            chapter(1, Some("né"))
        );
        assert_eq!(
            resolve(0, " /OEBPS/text/notes%201.xhtml?x=1#n2 "),
            chapter(1, Some("n2"))
        );
        assert_eq!(resolve(1, "#top"), chapter(1, Some("top")));
        assert_eq!(resolve(1, "/OEBPS/text/c1.xhtml#"), chapter(0, None));
    }

    #[test]
    fn test_resolve_link_keeps_only_safe_schemes() {
        let chapters = chapters();
        let resolve = |href| resolve_link(&chapters, 0, href);
        assert_eq!(
            resolve("HTTPS://example.org/a b"),
            LinkTarget::Web("HTTPS://example.org/a b".into())
        );
        assert_eq!(
            resolve("mailto:someone@example.org"),
            LinkTarget::Web("mailto:someone@example.org".into())
        );
        for other in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "steam://run/1",
            "/OEBPS/images/cover.jpg",
            "",
            "   ",
            "https://example.org/\u{1b}]52;c;x",
        ] {
            assert_eq!(resolve(other), LinkTarget::Other, "{other:?}");
        }
        assert_eq!(
            resolve_link(&[], 0, "#top"),
            LinkTarget::Other,
            "no chapter"
        );
    }

    #[test]
    fn test_scheme_needs_a_letter_first() {
        assert_eq!(scheme("svn+ssh://host"), Some("svn+ssh"));
        assert_eq!(scheme("1http://host"), None);
        assert_eq!(scheme("/a:b"), None);
        assert_eq!(scheme("plain"), None);
    }

    #[test]
    fn test_percent_decode_keeps_malformed_escapes() {
        assert_eq!(percent_decode("a%20b"), "a b");
        assert_eq!(percent_decode("%zz%4"), "%zz%4");
    }
}
