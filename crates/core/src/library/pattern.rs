//! Rename patterns (`[library] pattern`): `<field>` placeholders, `[…]`
//! optional groups and `/` folders, rendered into a sanitised relative path.

use std::{fmt, iter::Peekable, path::PathBuf, str::CharIndices, str::FromStr};

use super::layout::sanitise;
use crate::{BookFormat, BookMetadata, Error, Result};

/// Value written for an empty placeholder outside an optional group.
const UNKNOWN: &str = "Unknown";
/// Title written when a book has none and no fallback is given.
const UNTITLED: &str = "Untitled";
/// File name used when every part of the rendered path is empty.
const EMPTY_NAME: &str = "book";
/// Folder separator inside rendered text (field values never contain it).
const SEPARATOR: char = '/';

/// A field a [`Pattern`] can insert, written `<name>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Placeholder {
    /// `<author>`: the first author.
    Author,
    /// `<title>`: the title.
    Title,
    /// `<saga>`: the series name.
    Saga,
    /// `<number>`: the position in the series (`2`, `1.5`).
    Number,
    /// `<year>`: the publication year.
    Year,
    /// `<language>`: the BCP 47 language tag.
    Language,
    /// `<publisher>`: the publisher.
    Publisher,
    /// `<isbn>`: the ISBN-10 when the ISBN has one (978 prefix), else the
    /// ISBN-13.
    Isbn,
    /// `<ean>`: the 13-digit EAN (ISBN-13) printed under the barcode.
    Ean,
}

impl Placeholder {
    /// Every placeholder, in documentation order.
    pub const ALL: [Self; 9] = [
        Self::Author,
        Self::Title,
        Self::Saga,
        Self::Number,
        Self::Year,
        Self::Language,
        Self::Publisher,
        Self::Isbn,
        Self::Ean,
    ];

    /// Name written between `<` and `>`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Author => "author",
            Self::Title => "title",
            Self::Saga => "saga",
            Self::Number => "number",
            Self::Year => "year",
            Self::Language => "language",
            Self::Publisher => "publisher",
            Self::Isbn => "isbn",
            Self::Ean => "ean",
        }
    }

    /// Parses [`Placeholder::name`] back.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|placeholder| placeholder.name() == name)
    }

    /// Value of the field in `metadata`; `None` when it is empty.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::{BookMetadata, Isbn, library::Placeholder};
    ///
    /// let metadata = BookMetadata {
    ///     isbn: Some(Isbn::parse("9780306406157").unwrap()),
    ///     series_index: Some(1.5),
    ///     ..Default::default()
    /// };
    /// assert_eq!(Placeholder::Isbn.value(&metadata).as_deref(), Some("0306406152"));
    /// assert_eq!(Placeholder::Ean.value(&metadata).as_deref(), Some("9780306406157"));
    /// assert_eq!(Placeholder::Number.value(&metadata).as_deref(), Some("1.5"));
    /// assert_eq!(Placeholder::Title.value(&metadata), None);
    /// ```
    #[must_use]
    pub fn value(self, metadata: &BookMetadata) -> Option<String> {
        let value = match self {
            Self::Author => metadata.authors.first().cloned(),
            Self::Title => metadata.title.clone(),
            Self::Saga => metadata.series.clone(),
            Self::Number => metadata.series_index.map(|number| number.to_string()),
            Self::Year => metadata.year.map(|year| year.to_string()),
            Self::Language => metadata.language.clone(),
            Self::Publisher => metadata.publisher.clone(),
            Self::Isbn => metadata
                .isbn
                .as_ref()
                .map(|isbn| isbn.to_isbn10().unwrap_or_else(|| isbn.to_string())),
            Self::Ean => metadata.isbn.as_ref().map(ToString::to_string),
        };
        value.filter(|text| !text.trim().is_empty())
    }
}

impl fmt::Display for Placeholder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "<{}>", self.name())
    }
}

/// A parsed piece of a pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    Text(String),
    Separator,
    Field(Placeholder),
    /// Dropped entirely when one of its own placeholders is empty.
    Group(Vec<Node>),
}

/// How book files are named: the path of a file relative to the library
/// folder, without its extension.
///
/// - `<author>`, `<title>`, `<saga>`, `<number>`, `<year>`, `<language>`,
///   `<publisher>`, `<isbn>`, `<ean>` insert a field (see [`Placeholder`]);
///   an empty field outside a group is written `Unknown`;
/// - `[…]` is an optional group, left out when a placeholder directly inside
///   it is empty (groups nest);
/// - `/` starts a folder; `\` makes the next character literal.
///
/// Every folder and file name is made safe for Windows and FAT (see the
/// sanitising rules of the managed layout); `/` inside a field never creates
/// a folder; empty folders are skipped.
///
/// # Examples
///
/// ```
/// use std::path::PathBuf;
/// use exlibrust_core::{BookFormat, BookMetadata, library::Pattern};
///
/// let pattern: Pattern = "<author>/[<saga>/][<number> - ]<title>[ (<year>)]".parse()?;
/// let dune = BookMetadata {
///     title: Some("Dune".into()),
///     authors: vec!["Frank Herbert".into()],
///     series: Some("Dune".into()),
///     series_index: Some(1.0),
///     ..Default::default()
/// };
/// assert_eq!(
///     pattern.render(&dune, BookFormat::Epub),
///     PathBuf::from("Frank Herbert/Dune/1 - Dune.epub")
/// );
/// # Ok::<(), exlibrust_core::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    source: String,
    nodes: Vec<Node>,
}

impl Pattern {
    /// Pattern used when none is configured.
    pub const DEFAULT: &'static str = "<author>/[<saga>/][<number> - ]<title>[ (<year>)]";

    /// Parses a pattern.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidPattern`] for an empty pattern, one without any
    /// placeholder, an unknown placeholder, an unclosed `<` or `[`, a stray
    /// `>` or `]`, a trailing `\`, or a `/` at the start or the end.
    pub fn parse(source: &str) -> Result<Self> {
        if source.trim().is_empty() {
            return Err(Error::InvalidPattern("the pattern is empty".into()));
        }
        let mut characters = source.char_indices().peekable();
        let nodes = parse_nodes(source, &mut characters, None)?;
        if !has_placeholder(&nodes) {
            return Err(Error::InvalidPattern(format!(
                "{source:?} has no placeholder (expected one of: {})",
                placeholder_list()
            )));
        }
        if nodes.first() == Some(&Node::Separator) {
            return Err(Error::InvalidPattern(
                "the pattern must not start with `/`: paths are relative to the library".into(),
            ));
        }
        if nodes.last() == Some(&Node::Separator) {
            return Err(Error::InvalidPattern(
                "the pattern must not end with `/`: its last part names the file".into(),
            ));
        }
        Ok(Self {
            source: source.to_owned(),
            nodes,
        })
    }

    /// The pattern as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.source
    }

    /// Relative path of a file with this metadata and format. A missing
    /// title is written `Untitled`.
    #[must_use]
    pub fn render(&self, metadata: &BookMetadata, format: BookFormat) -> PathBuf {
        self.render_with(metadata, format, UNTITLED)
    }

    /// [`Pattern::render`] using `fallback_title` (usually the original file
    /// stem) for a missing title.
    pub(crate) fn render_with(
        &self,
        metadata: &BookMetadata,
        format: BookFormat,
        fallback_title: &str,
    ) -> PathBuf {
        let mut text = String::new();
        render_nodes(&self.nodes, metadata, fallback_title, &mut text);
        let parts: Vec<String> = text
            .split(SEPARATOR)
            .map(|part| sanitise(part, ""))
            .filter(|part| !part.is_empty())
            .collect();
        let (file, folders) = parts
            .split_last()
            .map_or((EMPTY_NAME, &[][..]), |(file, folders)| {
                (file.as_str(), folders)
            });
        let mut path: PathBuf = folders.iter().collect();
        path.push(format!("{file}.{}", format.extension()));
        path
    }
}

impl Default for Pattern {
    /// [`Pattern::DEFAULT`]: `<author>/[<saga>/][<number> - ]<title>[ (<year>)]`.
    fn default() -> Self {
        Self {
            source: Self::DEFAULT.to_owned(),
            nodes: vec![
                Node::Field(Placeholder::Author),
                Node::Separator,
                Node::Group(vec![Node::Field(Placeholder::Saga), Node::Separator]),
                Node::Group(vec![
                    Node::Field(Placeholder::Number),
                    Node::Text(" - ".into()),
                ]),
                Node::Field(Placeholder::Title),
                Node::Group(vec![
                    Node::Text(" (".into()),
                    Node::Field(Placeholder::Year),
                    Node::Text(")".into()),
                ]),
            ],
        }
    }
}

impl FromStr for Pattern {
    type Err = Error;

    fn from_str(source: &str) -> Result<Self> {
        Self::parse(source)
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.source)
    }
}

/// Parses until the end, or until the `]` closing the group opened at
/// `group` (byte offset of its `[`).
fn parse_nodes(
    source: &str,
    characters: &mut Peekable<CharIndices<'_>>,
    group: Option<usize>,
) -> Result<Vec<Node>> {
    let mut nodes = Vec::new();
    let mut text = String::new();
    while let Some((offset, character)) = characters.next() {
        let special = matches!(character, '<' | '>' | '[' | ']' | '/');
        if !special {
            if character == '\\' {
                let (_, escaped) = characters
                    .next()
                    .ok_or_else(|| error_at(source, offset, "trailing `\\`"))?;
                text.push(escaped);
            } else {
                text.push(character);
            }
            continue;
        }
        if !text.is_empty() {
            nodes.push(Node::Text(std::mem::take(&mut text)));
        }
        match character {
            '/' => nodes.push(Node::Separator),
            '<' => nodes.push(Node::Field(parse_placeholder(source, characters, offset)?)),
            '[' => nodes.push(Node::Group(parse_nodes(source, characters, Some(offset))?)),
            ']' if group.is_some() => return Ok(nodes),
            _ => {
                return Err(error_at(
                    source,
                    offset,
                    &format!("unexpected `{character}` (write `\\{character}` for the character)"),
                ));
            }
        }
    }
    if !text.is_empty() {
        nodes.push(Node::Text(text));
    }
    match group {
        Some(start) => Err(error_at(source, start, "unclosed `[`")),
        None => Ok(nodes),
    }
}

/// Reads a placeholder name after the `<` at `start`.
fn parse_placeholder(
    source: &str,
    characters: &mut Peekable<CharIndices<'_>>,
    start: usize,
) -> Result<Placeholder> {
    let mut name = String::new();
    for (_, character) in characters.by_ref() {
        if character == '>' {
            return Placeholder::parse(&name).ok_or_else(|| {
                error_at(
                    source,
                    start,
                    &format!(
                        "unknown placeholder `<{name}>` (expected one of: {})",
                        placeholder_list()
                    ),
                )
            });
        }
        name.push(character);
    }
    Err(error_at(source, start, "unclosed `<`"))
}

fn has_placeholder(nodes: &[Node]) -> bool {
    nodes.iter().any(|node| match node {
        Node::Field(_) => true,
        Node::Group(inner) => has_placeholder(inner),
        Node::Text(_) | Node::Separator => false,
    })
}

fn placeholder_list() -> String {
    Placeholder::ALL
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// An [`Error::InvalidPattern`] pointing at the 1-based character column of
/// `offset`.
fn error_at(source: &str, offset: usize, message: &str) -> Error {
    let column = source[..offset].chars().count() + 1;
    Error::InvalidPattern(format!("column {column}: {message}"))
}

/// Appends `nodes` to `out`; returns false when a placeholder was empty (the
/// caller drops a group then).
fn render_nodes(
    nodes: &[Node],
    metadata: &BookMetadata,
    fallback_title: &str,
    out: &mut String,
) -> bool {
    let mut complete = true;
    for node in nodes {
        match node {
            Node::Text(text) => push_text(out, text),
            Node::Separator => out.push(SEPARATOR),
            Node::Field(placeholder) => match placeholder.value(metadata) {
                Some(value) => push_text(out, &value),
                None => {
                    complete = false;
                    let fallback = match placeholder {
                        Placeholder::Title if !fallback_title.trim().is_empty() => fallback_title,
                        Placeholder::Title => UNTITLED,
                        _ => UNKNOWN,
                    };
                    push_text(out, fallback);
                }
            },
            Node::Group(inner) => {
                let mut part = String::new();
                if render_nodes(inner, metadata, fallback_title, &mut part) {
                    out.push_str(&part);
                }
            }
        }
    }
    complete
}

/// Text from a field or the pattern never creates a folder.
fn push_text(out: &mut String, text: &str) {
    out.extend(text.chars().map(|character| {
        if character == SEPARATOR {
            '_'
        } else {
            character
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Isbn;

    fn dune() -> BookMetadata {
        BookMetadata {
            title: Some("Dune".into()),
            authors: vec!["Frank Herbert".into(), "Other".into()],
            series: Some("Dune Chronicles".into()),
            series_index: Some(1.0),
            year: Some(1965),
            language: Some("en".into()),
            publisher: Some("Chilton".into()),
            isbn: Some(Isbn::parse("9780441013593").unwrap()),
            ..Default::default()
        }
    }

    fn render(pattern: &str, metadata: &BookMetadata) -> String {
        Pattern::parse(pattern)
            .unwrap()
            .render(metadata, BookFormat::Epub)
            .to_string_lossy()
            .into_owned()
    }

    fn parse_error(pattern: &str) -> String {
        match Pattern::parse(pattern) {
            Err(Error::InvalidPattern(message)) => message,
            other => panic!("expected a pattern error for {pattern:?}, got {other:?}"),
        }
    }

    #[test]
    fn test_default_matches_its_source() {
        let parsed = Pattern::parse(Pattern::DEFAULT).unwrap();
        assert_eq!(parsed, Pattern::default());
        assert_eq!(Pattern::default().as_str(), Pattern::DEFAULT);
        assert_eq!(Pattern::default().to_string(), Pattern::DEFAULT);
    }

    #[test]
    fn test_default_renders_series_folders() {
        let pattern = Pattern::default();
        assert_eq!(
            pattern.render(&dune(), BookFormat::Epub),
            PathBuf::from("Frank Herbert/Dune Chronicles/1 - Dune (1965).epub")
        );
        let standalone = BookMetadata {
            series: None,
            series_index: None,
            year: None,
            ..dune()
        };
        assert_eq!(
            pattern.render(&standalone, BookFormat::Cbz),
            PathBuf::from("Frank Herbert/Dune.cbz")
        );
    }

    #[test]
    fn test_every_placeholder_is_rendered() {
        let pattern = "<author>|<title>|<saga>|<number>|<year>|<language>|<publisher>|<isbn>|<ean>";
        assert_eq!(
            render(&pattern.replace('|', " "), &dune()),
            "Frank Herbert Dune Dune Chronicles 1 1965 en Chilton 0441013597 9780441013593.epub"
        );
    }

    #[test]
    fn test_isbn_without_isbn10_falls_back_to_isbn13() {
        let metadata = BookMetadata {
            isbn: Some(Isbn::parse("979-10-90636-07-1").unwrap()),
            ..Default::default()
        };
        assert_eq!(
            render("<isbn> <ean>", &metadata),
            "9791090636071 9791090636071.epub"
        );
    }

    #[test]
    fn test_fractional_numbers_keep_their_decimals() {
        let metadata = BookMetadata {
            series_index: Some(1.5),
            ..Default::default()
        };
        assert_eq!(Placeholder::Number.value(&metadata).as_deref(), Some("1.5"));
    }

    #[test]
    fn test_empty_fields_outside_groups_use_fallbacks() {
        assert_eq!(
            render("<author> - <title> <year>", &BookMetadata::default()),
            "Unknown - Untitled Unknown.epub"
        );
        let blank = BookMetadata {
            title: Some("  ".into()),
            ..Default::default()
        };
        let pattern = Pattern::parse("<title>").unwrap();
        assert_eq!(
            pattern.render_with(&blank, BookFormat::Cbz, "scan_001"),
            PathBuf::from("scan_001.cbz")
        );
        assert_eq!(
            pattern.render_with(&blank, BookFormat::Cbz, " "),
            PathBuf::from("Untitled.cbz")
        );
    }

    #[test]
    fn test_groups_vanish_only_for_their_own_fields() {
        let metadata = BookMetadata {
            title: Some("Dune".into()),
            series: Some("Dune".into()),
            ..Default::default()
        };
        assert_eq!(
            render("[<saga>[ #<number>] - ]<title>", &metadata),
            "Dune - Dune.epub",
            "the inner group goes, the outer one stays"
        );
        assert_eq!(render("[<year> <saga> - ]<title>", &metadata), "Dune.epub");
        assert_eq!(render("[static ]<title>", &metadata), "static Dune.epub");
    }

    #[test]
    fn test_field_values_never_create_folders() {
        let metadata = BookMetadata {
            title: Some("../../etc/passwd".into()),
            authors: vec!["AC/DC".into()],
            ..Default::default()
        };
        assert_eq!(
            render("<author>/<title>", &metadata),
            "AC_DC/_.._etc_passwd.epub"
        );
        let dots = BookMetadata {
            title: Some("..".into()),
            authors: vec![".".into()],
            ..Default::default()
        };
        assert_eq!(render("<author>/<title>", &dots), "book.epub");
    }

    #[test]
    fn test_parts_are_sanitised_and_empty_folders_skipped() {
        let metadata = BookMetadata {
            title: Some("What? <Why>".into()),
            ..Default::default()
        };
        assert_eq!(
            render("[<saga>]/con/<title>. ", &metadata),
            "_con/What_ _Why_.epub"
        );
        assert_eq!(render("a//<title>", &metadata), "a/What_ _Why_.epub");
        assert_eq!(render("\\[x\\] <title>", &metadata), "[x] What_ _Why_.epub");
        assert_eq!(render("a\\/b <title>", &metadata), "a_b What_ _Why_.epub");
    }

    #[test]
    fn test_parse_errors_say_what_and_where() {
        assert_eq!(parse_error(" "), "the pattern is empty");
        assert!(parse_error("books/static").contains("has no placeholder"));
        assert!(parse_error("[static]").contains("has no placeholder"));
        assert_eq!(
            parse_error("<title> <auther>"),
            "column 9: unknown placeholder `<auther>` (expected one of: <author>, <title>, \
             <saga>, <number>, <year>, <language>, <publisher>, <isbn>, <ean>)"
        );
        assert_eq!(parse_error("<title"), "column 1: unclosed `<`");
        assert_eq!(parse_error("é[<title>"), "column 2: unclosed `[`");
        assert!(parse_error("<title>]").starts_with("column 8: unexpected `]`"));
        assert!(parse_error("<title> >").starts_with("column 9: unexpected `>`"));
        assert_eq!(parse_error("<title>\\"), "column 8: trailing `\\`");
        assert!(parse_error("/<title>").contains("must not start with `/`"));
        assert!(parse_error("<title>/").contains("must not end with `/`"));
    }

    #[test]
    fn test_placeholder_names_round_trip() {
        for placeholder in Placeholder::ALL {
            assert_eq!(Placeholder::parse(placeholder.name()), Some(placeholder));
        }
        assert_eq!(Placeholder::parse("series"), None);
        assert_eq!(Placeholder::Saga.to_string(), "<saga>");
    }

    #[test]
    fn test_from_str_parses() {
        let pattern: Pattern = "<title>".parse().unwrap();
        assert_eq!(pattern.as_str(), "<title>");
    }
}
