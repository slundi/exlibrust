//! Managed-mode file layout: `<Author>/<Title> (<id>)/<Title> - <Author>.<ext>`
//! with names that are valid on Linux, macOS and Windows (FAT/exFAT too).

use std::path::PathBuf;

use crate::{BookFormat, BookMetadata};

/// Longest name component we produce, in characters (well under the usual
/// 255-byte limit even with multi-byte characters).
const MAX_COMPONENT: usize = 80;

/// Names Windows refuses for files, whatever the extension.
const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Path of a managed book file, relative to the library root.
///
/// The id in the folder name keeps two books with the same title and author
/// apart; `fallback_title` (usually the original file stem) is used when the
/// metadata has no title.
pub(crate) fn managed_path(
    id: i64,
    metadata: &BookMetadata,
    format: BookFormat,
    fallback_title: &str,
) -> PathBuf {
    let author = sanitise(
        metadata.authors.first().map_or("Unknown", String::as_str),
        "Unknown",
    );
    let title = sanitise(
        metadata.title.as_deref().unwrap_or(fallback_title),
        "Untitled",
    );
    let file = sanitise(&format!("{title} - {author}"), "book");
    PathBuf::from(&author)
        .join(format!("{title} ({id})"))
        .join(format!("{file}.{}", format.extension()))
}

/// Makes `name` safe as a single path component.
pub(crate) fn sanitise(name: &str, fallback: &str) -> String {
    let replaced: String = name
        .chars()
        .map(|character| match character {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            control if control.is_control() => '_',
            other => other,
        })
        .take(MAX_COMPONENT)
        .collect();
    // Windows strips trailing dots and spaces; a leading dot hides the file.
    let trimmed = replaced
        .trim()
        .trim_end_matches(['.', ' '])
        .trim_start_matches('.')
        .trim();
    if trimmed.is_empty() {
        return fallback.to_owned();
    }
    let stem = trimmed
        .split('.')
        .next()
        .unwrap_or(trimmed)
        .to_ascii_lowercase();
    if RESERVED.contains(&stem.as_str()) {
        return format!("_{trimmed}");
    }
    trimmed.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_managed_path_uses_author_title_and_id() {
        let metadata = BookMetadata {
            title: Some("Dune".into()),
            authors: vec!["Frank Herbert".into(), "Other".into()],
            ..Default::default()
        };
        assert_eq!(
            managed_path(7, &metadata, BookFormat::Epub, "ignored"),
            PathBuf::from("Frank Herbert/Dune (7)/Dune - Frank Herbert.epub")
        );
    }

    #[test]
    fn test_managed_path_falls_back_for_missing_metadata() {
        let path = managed_path(3, &BookMetadata::default(), BookFormat::Cbz, "scan_001");
        assert_eq!(
            path,
            PathBuf::from("Unknown/scan_001 (3)/scan_001 - Unknown.cbz")
        );
        let blank = managed_path(4, &BookMetadata::default(), BookFormat::Cb7, " ... ");
        assert_eq!(
            blank,
            PathBuf::from("Unknown/Untitled (4)/Untitled - Unknown.cb7")
        );
    }

    #[test]
    fn test_sanitise_replaces_forbidden_characters() {
        assert_eq!(sanitise("AC/DC: Live? <2024>", "x"), "AC_DC_ Live_ _2024_");
        assert_eq!(sanitise("tab\there", "x"), "tab_here");
        assert_eq!(sanitise("..", "x"), "x");
        assert_eq!(sanitise(".hidden", "x"), "hidden");
        assert_eq!(sanitise("trailing. . ", "x"), "trailing");
    }

    #[test]
    fn test_sanitise_avoids_windows_reserved_names() {
        assert_eq!(sanitise("CON", "x"), "_CON");
        assert_eq!(sanitise("nul.txt", "x"), "_nul.txt");
        assert_eq!(sanitise("Console", "x"), "Console");
    }

    #[test]
    fn test_sanitise_truncates_long_names() {
        let long = "é".repeat(200);
        assert_eq!(sanitise(&long, "x").chars().count(), MAX_COMPONENT);
    }
}
