//! Text and JSON renderings of books, e-readers and import reports.

use exlibrust_core::{
    Book, BookSummary, Device, Document, DuplicateReason, ImportReport, MediaKind, Progress,
};

use super::json::Json;
use crate::{
    app::view::{FIELD_NAMES, human_size, media_kind_name},
    logger::utc_timestamp,
};

/// Widest column of the book table, in characters.
const MAX_COLUMN: usize = 40;
/// Width of the labels of `info`.
const LABEL_WIDTH: usize = 11;

/// Slug of a duplicate reason (JSON).
pub fn duplicate_reason(reason: DuplicateReason) -> &'static str {
    match reason {
        DuplicateReason::SameFile => "same_file",
        DuplicateReason::SameIsbn => "same_isbn",
        DuplicateReason::SameTitleAndAuthor => "same_title_and_author",
    }
}

/// Reason of a skipped duplicate, followed by "book <id>" in messages.
pub fn duplicate_text(reason: DuplicateReason) -> &'static str {
    match reason {
        DuplicateReason::SameFile => "same file as",
        DuplicateReason::SameIsbn => "same ISBN as",
        DuplicateReason::SameTitleAndAuthor => "same title and author as",
    }
}

/// Import report as JSON.
pub fn import_json(report: &ImportReport) -> Json {
    Json::Object(vec![
        (
            "added",
            Json::Array(report.added.iter().map(|id| Json::Int(id.0)).collect()),
        ),
        (
            "duplicates",
            Json::Array(
                report
                    .duplicates
                    .iter()
                    .map(|duplicate| {
                        Json::Object(vec![
                            ("path", path_json(&duplicate.path)),
                            ("existing", Json::Int(duplicate.existing.0)),
                            ("reason", duplicate_reason(duplicate.reason).into()),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "failures",
            Json::Array(
                report
                    .failures
                    .iter()
                    .map(|failure| {
                        Json::Object(vec![
                            ("path", path_json(&failure.path)),
                            ("error", failure.error.to_string().into()),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

/// Book list as a JSON array.
pub fn summary_json(books: &[BookSummary]) -> Json {
    Json::Array(
        books
            .iter()
            .map(|book| {
                Json::Object(vec![
                    ("id", Json::Int(book.id.0)),
                    ("title", book.title.clone().into()),
                    ("authors", book.authors.clone().into()),
                    ("series", book.series.clone().into()),
                    ("series_index", book.series_index.into()),
                    ("language", book.language.clone().into()),
                    ("kind", media_kind_name(book.media_kind).into()),
                    (
                        "format",
                        book.format.map(|format| format.extension()).into(),
                    ),
                    ("missing", book.missing.into()),
                ])
            })
            .collect(),
    )
}

/// Book list as aligned columns: ID, title, authors, series, format.
/// A `!` before the title marks missing files.
pub fn summary_table(books: &[BookSummary]) -> String {
    let rows: Vec<[String; 5]> = books
        .iter()
        .map(|book| {
            let title = book.title.as_deref().unwrap_or("Untitled");
            [
                book.id.to_string(),
                if book.missing {
                    format!("! {title}")
                } else {
                    title.to_owned()
                },
                book.authors.join(", "),
                series_text(book.series.as_deref(), book.series_index),
                book.format
                    .map(|format| format.extension().to_owned())
                    .unwrap_or_default(),
            ]
        })
        .collect();
    let header = ["ID", "Title", "Authors", "Series", "Format"].map(str::to_owned);
    let cells: Vec<[String; 5]> = std::iter::once(header)
        .chain(rows)
        .map(|row| row.map(|cell| truncate(&cell, MAX_COLUMN)))
        .collect();
    let widths: Vec<usize> = (0..5)
        .map(|column| {
            cells
                .iter()
                .map(|row| row[column].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut table = String::new();
    for row in &cells {
        let mut line = String::new();
        for (column, cell) in row.iter().enumerate() {
            let width = widths[column];
            let padded = if column == 0 {
                format!("{cell:>width$}  ")
            } else {
                format!("{cell:<width$}  ")
            };
            line.push_str(&padded);
        }
        table.push_str(line.trim_end());
        table.push('\n');
    }
    table
}

/// One book with its files and reading progress, as text.
pub fn book_text(book: &Book, progress: Option<&Progress>) -> String {
    let metadata = &book.metadata;
    let mut lines = Vec::new();
    let mut field = |label: &str, value: String| {
        if !value.is_empty() {
            lines.push(format!("{:<LABEL_WIDTH$}{value}", format!("{label}:")));
        }
    };
    field("ID", book.id.to_string());
    field(
        "Title",
        metadata
            .title
            .clone()
            .unwrap_or_else(|| "Untitled".to_owned()),
    );
    field("Authors", metadata.authors.join(", "));
    field(
        "Series",
        series_text(metadata.series.as_deref(), metadata.series_index),
    );
    field("Kind", media_kind_name(book.media_kind).to_owned());
    field("Language", metadata.language.clone().unwrap_or_default());
    field("Publisher", metadata.publisher.clone().unwrap_or_default());
    field(
        "Year",
        metadata
            .year
            .map(|year| year.to_string())
            .unwrap_or_default(),
    );
    field(
        "ISBN",
        metadata
            .isbn
            .as_ref()
            .map(|isbn| isbn.as_isbn13().to_owned())
            .unwrap_or_default(),
    );
    field("Tags", metadata.tags.join(", "));
    field("Locked", locked_names(book).join(", "));
    field("Added", timestamp(book.added_at));
    field("Updated", timestamp(book.updated_at));
    field(
        "Read",
        progress.map_or_else(String::new, |progress| {
            format!("{:.0}%", progress.fraction * 100.0)
        }),
    );
    for file in &book.files {
        let mut text = format!(
            "{} ({}, {})",
            file.path.display(),
            file.format.extension(),
            human_size(file.size)
        );
        if file.missing {
            text.push_str(" missing");
        }
        field("File", text);
    }
    let mut text = lines.join("\n");
    text.push('\n');
    let synopsis = metadata
        .synopsis
        .as_deref()
        .map(|synopsis| Document::from_synopsis(synopsis).to_text())
        .unwrap_or_default();
    if !synopsis.is_empty() {
        text.push('\n');
        text.push_str(&synopsis);
        text.push('\n');
    }
    text
}

/// One book as JSON.
pub fn book_json(book: &Book, progress: Option<&Progress>) -> Json {
    let metadata = &book.metadata;
    let files = book
        .files
        .iter()
        .map(|file| {
            Json::Object(vec![
                ("path", path_json(&file.path)),
                ("format", file.format.extension().into()),
                ("size", file.size.into()),
                ("hash", file.hash.clone().into()),
                ("missing", file.missing.into()),
                ("managed", file.managed.into()),
            ])
        })
        .collect();
    Json::Object(vec![
        ("id", Json::Int(book.id.0)),
        ("title", metadata.title.clone().into()),
        ("authors", metadata.authors.clone().into()),
        ("series", metadata.series.clone().into()),
        ("series_index", metadata.series_index.into()),
        ("kind", kind_json(book.media_kind)),
        ("language", metadata.language.clone().into()),
        ("publisher", metadata.publisher.clone().into()),
        ("year", metadata.year.map(i64::from).into()),
        (
            "isbn",
            metadata
                .isbn
                .as_ref()
                .map(|isbn| isbn.as_isbn13().to_owned())
                .into(),
        ),
        ("tags", metadata.tags.clone().into()),
        ("synopsis", metadata.synopsis.clone().into()),
        ("locked", locked_names(book).into()),
        ("has_cover", book.has_cover.into()),
        ("added_at", timestamp(book.added_at).into()),
        ("updated_at", timestamp(book.updated_at).into()),
        (
            "progress",
            progress.map(|progress| progress.fraction).into(),
        ),
        ("files", Json::Array(files)),
    ])
}

/// An e-reader as JSON.
pub fn device_json(device: &Device) -> Json {
    Json::Object(vec![
        ("key", device.key.clone().into()),
        ("label", device.label.clone().into()),
        ("profile", device.profile.name.clone().into()),
        ("root", path_json(&device.root)),
        ("folder", path_json(&device.books_folder())),
        ("free", device.free_space().into()),
        (
            "formats",
            device
                .profile
                .formats
                .iter()
                .map(|format| format.extension())
                .collect::<Vec<_>>()
                .into(),
        ),
    ])
}

fn kind_json(kind: MediaKind) -> Json {
    media_kind_name(kind).into()
}

fn path_json(path: &std::path::Path) -> Json {
    path.display().to_string().into()
}

fn locked_names(book: &Book) -> Vec<&'static str> {
    FIELD_NAMES
        .iter()
        .filter(|(set, _)| book.locked.contains(*set))
        .map(|(_, name)| *name)
        .collect()
}

fn series_text(series: Option<&str>, index: Option<f32>) -> String {
    match (series, index) {
        (Some(series), Some(index)) => format!("{series} #{index}"),
        (Some(series), None) => series.to_owned(),
        (None, _) => String::new(),
    }
}

/// `YYYY-MM-DDTHH:MM:SSZ`; negative times (before 1970) are clamped.
fn timestamp(seconds: i64) -> String {
    utc_timestamp(u64::try_from(seconds).unwrap_or(0))
}

/// `text` cut to `width` characters, `…` marking the cut.
fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_owned();
    }
    let kept: String = text.chars().take(width.saturating_sub(1)).collect();
    format!("{kept}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_truncate_marks_the_cut() {
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("abcdefghij", 5), "abcd…");
        assert_eq!(truncate("éééééé", 3), "éé…");
    }

    #[test]
    fn test_series_text() {
        assert_eq!(series_text(Some("Dune"), Some(1.0)), "Dune #1");
        assert_eq!(series_text(Some("Dune"), Some(1.5)), "Dune #1.5");
        assert_eq!(series_text(Some("Dune"), None), "Dune");
        assert_eq!(series_text(None, Some(2.0)), "");
    }

    #[test]
    fn test_duplicate_reasons() {
        assert_eq!(duplicate_reason(DuplicateReason::SameIsbn), "same_isbn");
        assert_eq!(
            duplicate_text(DuplicateReason::SameTitleAndAuthor),
            "same title and author as"
        );
        assert_eq!(duplicate_text(DuplicateReason::SameFile), "same file as");
        assert_eq!(duplicate_text(DuplicateReason::SameIsbn), "same ISBN as");
        assert_eq!(
            duplicate_reason(DuplicateReason::SameTitleAndAuthor),
            "same_title_and_author"
        );
        assert_eq!(duplicate_reason(DuplicateReason::SameFile), "same_file");
    }

    #[test]
    fn test_timestamp_clamps_negative_times() {
        assert_eq!(timestamp(-5), "1970-01-01T00:00:00Z");
        assert_eq!(timestamp(86_400), "1970-01-02T00:00:00Z");
    }
}
