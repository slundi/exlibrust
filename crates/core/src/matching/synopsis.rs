//! [`plain_synopsis`]: provider synopses (HTML from Google Books, Comic Vine
//! and AniList, markdown from MangaDex) as plain text for the library.

use crate::Document;

/// A synopsis as plain text: HTML read like the detail pane reads it
/// ([`Document::from_synopsis`]), then the markdown MangaDex writes
/// (`[text](address)` links, `**bold**`, `---` rules) reduced to its text.
/// `None` when nothing is left.
///
/// # Examples
///
/// ```
/// use exlibrust_core::matching::plain_synopsis;
///
/// assert_eq!(
///     plain_synopsis("<p>Set on <b>Arrakis</b>.</p><p>A classic.</p>").as_deref(),
///     Some("Set on Arrakis.\n\nA classic.")
/// );
/// assert_eq!(
///     plain_synopsis("**Guts** returns.\n\n---\n[Official](https://example.org)").as_deref(),
///     Some("Guts returns.\n\nOfficial")
/// );
/// assert_eq!(plain_synopsis("<p> </p>"), None);
/// ```
#[must_use]
pub fn plain_synopsis(synopsis: &str) -> Option<String> {
    let text = Document::from_synopsis(synopsis).to_text();
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        if is_rule(line) {
            continue;
        }
        let line = unlink(line).replace("**", "").replace("__", "");
        // No more than one blank line in a row once rules are gone.
        if line.trim().is_empty() && lines.last().is_none_or(|last| last.trim().is_empty()) {
            continue;
        }
        lines.push(line.trim_end().to_owned());
    }
    while lines.last().is_some_and(|last| last.is_empty()) {
        lines.pop();
    }
    let text = lines.join("\n");
    (!text.trim().is_empty()).then_some(text)
}

/// A markdown horizontal rule: three or more `-`, `*` or `_` alone.
fn is_rule(line: &str) -> bool {
    let line = line.trim();
    line.len() >= 3
        && ['-', '*', '_']
            .iter()
            .any(|mark| line.chars().all(|character| character == *mark))
}

/// `[text](address)` links replaced by their text.
fn unlink(line: &str) -> String {
    let mut text = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let link = rest[open + 1..].find("](").and_then(|close| {
            let target = &rest[open + 1 + close + 2..];
            let end = target.find(')')?;
            let address = &target[..end];
            (!address.contains(char::is_whitespace))
                .then_some((close, open + 1 + close + 2 + end + 1))
        });
        match link {
            Some((close, end)) => {
                text.push_str(&rest[..open]);
                text.push_str(&rest[open + 1..open + 1 + close]);
                rest = &rest[end..];
            }
            None => {
                text.push_str(&rest[..=open]);
                rest = &rest[open + 1..];
            }
        }
    }
    text.push_str(rest);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_plain_synopsis_reads_provider_html() {
        // AniList: text, line breaks as `<br>`, a source line.
        let anilist = "Fate has never tasted true power.\n<br><br>\n(Source: Seven Seas)";
        let text = plain_synopsis(anilist).unwrap();
        assert!(
            text.starts_with("Fate has never tasted true power."),
            "{text:?}"
        );
        assert!(text.ends_with("(Source: Seven Seas)"), "{text:?}");
        assert!(!text.contains('<'), "{text:?}");
        // Comic Vine: headings, lists, entities.
        let comic_vine = "<h4>Story</h4><p>Retired heroes &amp; a murder.</p>\
                          <ul><li>Issue 1</li><li>Issue 2</li></ul>";
        assert_eq!(
            plain_synopsis(comic_vine).as_deref(),
            Some("Story\n\nRetired heroes & a murder.\n\n• Issue 1\n• Issue 2")
        );
    }

    #[test]
    fn test_plain_synopsis_reduces_markdown() {
        let mangadex = "From Dark Horse:\nHis name is __Guts__.\n\n---\n**Links:**\n\
                        - [Wikipedia](https://en.wikipedia.org/wiki/Berserk)\n***";
        assert_eq!(
            plain_synopsis(mangadex).as_deref(),
            Some("From Dark Horse:\nHis name is Guts.\n\nLinks:\n- Wikipedia")
        );
    }

    #[test]
    fn test_plain_text_is_kept() {
        assert_eq!(
            plain_synopsis("  Guts, a former mercenary.\n\nHe seeks revenge.  ").as_deref(),
            Some("Guts, a former mercenary.\n\nHe seeks revenge.")
        );
        assert_eq!(plain_synopsis(""), None);
        assert_eq!(plain_synopsis("---"), None);
    }

    #[test]
    fn test_unlink_keeps_brackets_that_are_not_links() {
        assert_eq!(
            unlink("[a](http://x) and [b](c d) [c]"),
            "a and [b](c d) [c]"
        );
        assert_eq!(unlink("[unclosed](http://x"), "[unclosed](http://x");
        assert_eq!(unlink("no links"), "no links");
    }
}
