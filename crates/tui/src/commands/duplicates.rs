//! `duplicates`: the groups of duplicates of the library (nothing changes but
//! the content signatures older books lack, a cache), or with `--check`
//! what an import of files and folders would add or skip.

use std::path::{Path, PathBuf};

use anyhow::Result;
use exlibrust_core::{
    BookFormat, BookId, Confidence, DuplicateCopy, DuplicateGroup, ImportCheck, ImportOptions,
    ImportProgress, ImportStage, Library, Limits, QualityReason,
};

use super::{
    Output, Status,
    json::Json,
    output::{duplicate_reason, duplicate_text},
    show_progress,
};
use crate::app::{
    duplicates_view::{confidence_name, reason_text},
    view::human_size,
};

/// Prints the groups of duplicates, strongest first, best copy first.
///
/// # Errors
///
/// Database or output errors.
pub fn report(
    library: &mut Library,
    limits: Limits,
    json: bool,
    output: &mut Output<'_>,
) -> Result<Status> {
    let show = output.progress;
    let progress = |stage: &'static str| {
        move |done: usize, total: usize| {
            if show && total > 0 {
                show_progress(&format!("{stage} {done}/{total}"));
            }
        }
    };
    let signed = library.update_signatures(limits, &progress("Computing signatures"))?;
    if signed > 0 {
        log::info!("content signatures computed for {signed} books");
    }
    let groups = library.find_duplicates(limits, &progress("Rating copies"))?;
    output.end_progress()?;
    if json {
        writeln!(
            output.out,
            "{}",
            Json::Array(groups.iter().map(group_json).collect())
        )?;
    } else {
        write!(output.out, "{}", groups_text(&groups))?;
    }
    Ok(Status::Success)
}

/// Prints what importing `paths` would do; unreadable files make the status
/// a partial failure, like an import.
///
/// # Errors
///
/// Database or output errors.
pub fn check(
    library: &Library,
    options: &ImportOptions,
    paths: &[PathBuf],
    json: bool,
    output: &mut Output<'_>,
) -> Result<Status> {
    let show = output.progress;
    let progress = |progress: ImportProgress| {
        if show && progress.stage == ImportStage::Reading {
            show_progress(&format!("Reading {}/{}", progress.done, progress.total));
        }
    };
    let check = library.check_import(paths, options, &progress)?;
    output.end_progress()?;
    let title = |id: BookId| {
        library
            .book(id)
            .ok()
            .map(|book| book.metadata.title.unwrap_or_else(|| "Untitled".to_owned()))
    };
    if json {
        writeln!(output.out, "{}", check_json(&check, &title))?;
    } else {
        write!(output.out, "{}", check_text(&check, &title))?;
    }
    for failure in &check.failures {
        writeln!(
            output.err,
            "Failed {}: {}",
            failure.path.display(),
            failure.error
        )?;
    }
    Ok(if check.failures.is_empty() {
        Status::Success
    } else {
        Status::PartialFailure
    })
}

/// The groups as text: a heading per group, then each copy (the one to
/// keep marked `*`) with its files and quality reasons.
fn groups_text(groups: &[DuplicateGroup]) -> String {
    if groups.is_empty() {
        return "No duplicates found.\n".to_owned();
    }
    let width = groups
        .iter()
        .flat_map(|group| &group.copies)
        .map(|copy| copy.book.id.to_string().len())
        .max()
        .unwrap_or(1);
    let mut text = String::new();
    for group in groups {
        text.push_str(&confidence_name(group));
        text.push('\n');
        let keep = group.recommended();
        for copy in &group.copies {
            let marker = if Some(copy.book.id) == keep { '*' } else { ' ' };
            text.push_str(&format!(
                "  {marker} {:>width$}  {}\n",
                copy.book.id,
                copy_heading(copy)
            ));
            let indent = " ".repeat(width + 6);
            for file in &copy.book.files {
                let missing = if file.missing { ", missing" } else { "" };
                text.push_str(&format!(
                    "{indent}{} ({}, {}{missing})\n",
                    file.path.display(),
                    file.format.extension(),
                    human_size(file.size)
                ));
            }
            let reasons: Vec<String> = copy.quality.reasons.iter().map(reason_text).collect();
            if !reasons.is_empty() {
                text.push_str(&format!("{indent}{}\n", reasons.join(" · ")));
            }
        }
        text.push('\n');
    }
    let books: usize = groups.iter().map(|group| group.copies.len()).sum();
    text.push_str(&format!(
        "{} {} of duplicates ({books} books); * marks the copy to keep.\n",
        groups.len(),
        if groups.len() == 1 { "group" } else { "groups" }
    ));
    text
}

/// "Title — Authors · 120 pages · score 12".
fn copy_heading(copy: &DuplicateCopy) -> String {
    let metadata = &copy.book.metadata;
    let mut heading = metadata
        .title
        .clone()
        .unwrap_or_else(|| "Untitled".to_owned());
    if !metadata.authors.is_empty() {
        heading.push_str(" — ");
        heading.push_str(&metadata.authors.join(", "));
    }
    if let Some(pages) = copy.pages {
        let unit = if pages == 1 { "page" } else { "pages" };
        heading.push_str(&format!(" · {pages} {unit}"));
    }
    heading.push_str(&format!(" · score {}", copy.quality.score));
    heading
}

fn confidence_slug(confidence: Confidence) -> &'static str {
    match confidence {
        Confidence::ExactCopy => "exact_copy",
        Confidence::SameContent => "same_content",
        Confidence::SameIsbn => "same_isbn",
        Confidence::SameMetadata => "same_metadata",
        Confidence::Doubtful => "doubtful",
    }
}

fn group_json(group: &DuplicateGroup) -> Json {
    Json::Object(vec![
        ("confidence", confidence_slug(group.confidence).into()),
        ("similarity", group.similarity.into()),
        ("recommended", group.recommended().map(|id| id.0).into()),
        (
            "copies",
            Json::Array(group.copies.iter().map(copy_json).collect()),
        ),
    ])
}

fn copy_json(copy: &DuplicateCopy) -> Json {
    let metadata = &copy.book.metadata;
    let files = copy
        .book
        .files
        .iter()
        .map(|file| {
            Json::Object(vec![
                ("path", path_json(&file.path)),
                ("format", file.format.extension().into()),
                ("size", file.size.into()),
                ("missing", file.missing.into()),
            ])
        })
        .collect();
    Json::Object(vec![
        ("id", Json::Int(copy.book.id.0)),
        ("title", metadata.title.clone().into()),
        ("authors", metadata.authors.clone().into()),
        ("series", metadata.series.clone().into()),
        ("series_index", metadata.series_index.into()),
        ("pages", copy.pages.map(count).into()),
        ("score", Json::Int(i64::from(copy.quality.score))),
        ("files", Json::Array(files)),
        (
            "reasons",
            Json::Array(copy.quality.reasons.iter().map(reason_json).collect()),
        ),
    ])
}

/// A quality reason: its slug, its values and the points it is worth.
fn reason_json(reason: &QualityReason) -> Json {
    let (slug, mut fields): (&str, Vec<(&'static str, Json)>) = match reason {
        QualityReason::Metadata { filled, locked } => (
            "metadata",
            vec![("filled", count(*filled)), ("locked", count(*locked))],
        ),
        QualityReason::Cover { width, height } => ("cover", size_fields(*width, *height)),
        QualityReason::NoCover => ("no_cover", Vec::new()),
        QualityReason::PageResolution { width, height } => {
            ("page_resolution", size_fields(*width, *height))
        }
        QualityReason::Format {
            format,
            epub_version,
        } => (
            "format",
            vec![
                ("format", format_json(*format)),
                ("epub_version", epub_version.map(i64::from).into()),
            ],
        ),
        QualityReason::TableOfContents { entries } => {
            ("table_of_contents", vec![("entries", count(*entries))])
        }
        QualityReason::BrokenChapters { broken, total } => (
            "broken_chapters",
            vec![("broken", count(*broken)), ("total", count(*total))],
        ),
        QualityReason::MissingFile => ("missing_file", Vec::new()),
        QualityReason::Unreadable { message } => {
            ("unreadable", vec![("message", message.clone().into())])
        }
        QualityReason::ReadingProgress { fraction } => {
            ("reading_progress", vec![("fraction", (*fraction).into())])
        }
        QualityReason::Bookmarks { count: bookmarks } => {
            ("bookmarks", vec![("count", count(*bookmarks))])
        }
    };
    let mut object = vec![("reason", slug.into())];
    object.append(&mut fields);
    object.push(("points", Json::Int(i64::from(reason.points()))));
    Json::Object(object)
}

/// What an import would do, as text: sections for the files already in
/// the library, repeated and new, then the counts.
fn check_text(check: &ImportCheck, title: &dyn Fn(BookId) -> Option<String>) -> String {
    let mut text = String::new();
    if !check.duplicates.is_empty() {
        text.push_str("Already in the library:\n");
        for duplicate in &check.duplicates {
            let book = match title(duplicate.existing) {
                Some(title) => format!("book {} “{title}”", duplicate.existing),
                None => format!("book {}", duplicate.existing),
            };
            text.push_str(&format!(
                "  {}: {} {book}\n",
                duplicate.path.display(),
                duplicate_text(duplicate.reason)
            ));
        }
    }
    if !check.repeated.is_empty() {
        text.push_str("Repeated in the checked files (only the first would be added):\n");
        for repeated in &check.repeated {
            text.push_str(&format!(
                "  {}: {} {}\n",
                repeated.path.display(),
                duplicate_text(repeated.reason),
                repeated.first.display()
            ));
        }
    }
    if !check.new.is_empty() {
        text.push_str("New:\n");
        for path in &check.new {
            text.push_str(&format!("  {}\n", path.display()));
        }
    }
    text.push_str(&format!(
        "{} new, {} already in the library, {} repeated",
        check.new.len(),
        check.duplicates.len(),
        check.repeated.len()
    ));
    if !check.failures.is_empty() {
        text.push_str(&format!(", {} unreadable", check.failures.len()));
    }
    text.push_str(".\n");
    text
}

fn check_json(check: &ImportCheck, title: &dyn Fn(BookId) -> Option<String>) -> Json {
    let duplicates = check
        .duplicates
        .iter()
        .map(|duplicate| {
            Json::Object(vec![
                ("path", path_json(&duplicate.path)),
                ("existing", Json::Int(duplicate.existing.0)),
                ("title", title(duplicate.existing).into()),
                ("reason", duplicate_reason(duplicate.reason).into()),
            ])
        })
        .collect();
    let repeated = check
        .repeated
        .iter()
        .map(|repeated| {
            Json::Object(vec![
                ("path", path_json(&repeated.path)),
                ("first", path_json(&repeated.first)),
                ("reason", duplicate_reason(repeated.reason).into()),
            ])
        })
        .collect();
    let failures = check
        .failures
        .iter()
        .map(|failure| {
            Json::Object(vec![
                ("path", path_json(&failure.path)),
                ("error", failure.error.to_string().into()),
            ])
        })
        .collect();
    Json::Object(vec![
        (
            "new",
            Json::Array(check.new.iter().map(|path| path_json(path)).collect()),
        ),
        ("duplicates", Json::Array(duplicates)),
        ("repeated", Json::Array(repeated)),
        ("failures", Json::Array(failures)),
    ])
}

fn size_fields(width: u32, height: u32) -> Vec<(&'static str, Json)> {
    vec![
        ("width", Json::Int(i64::from(width))),
        ("height", Json::Int(i64::from(height))),
    ]
}

fn format_json(format: BookFormat) -> Json {
    format.extension().into()
}

fn count(value: usize) -> Json {
    Json::from(u64::try_from(value).unwrap_or(u64::MAX))
}

fn path_json(path: &Path) -> Json {
    path.display().to_string().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_reasons_and_confidences_have_stable_slugs() {
        let reasons = [
            (QualityReason::NoCover, "no_cover"),
            (QualityReason::MissingFile, "missing_file"),
            (
                QualityReason::Unreadable {
                    message: "bad".into(),
                },
                "unreadable",
            ),
            (
                QualityReason::ReadingProgress { fraction: 0.5 },
                "reading_progress",
            ),
            (QualityReason::Bookmarks { count: 2 }, "bookmarks"),
            (
                QualityReason::BrokenChapters {
                    broken: 1,
                    total: 3,
                },
                "broken_chapters",
            ),
            (
                QualityReason::TableOfContents { entries: 4 },
                "table_of_contents",
            ),
            (
                QualityReason::PageResolution {
                    width: 800,
                    height: 1200,
                },
                "page_resolution",
            ),
            (
                QualityReason::Format {
                    format: BookFormat::Cbz,
                    epub_version: None,
                },
                "format",
            ),
        ];
        for (reason, slug) in reasons {
            let Json::Object(fields) = reason_json(&reason) else {
                panic!("an object");
            };
            assert_eq!(fields[0], ("reason", Json::from(slug)));
            assert_eq!(
                fields.last(),
                Some(&("points", Json::Int(i64::from(reason.points()))))
            );
        }
        assert_eq!(confidence_slug(Confidence::SameContent), "same_content");
        assert_eq!(confidence_slug(Confidence::SameMetadata), "same_metadata");
        assert_eq!(confidence_slug(Confidence::Doubtful), "doubtful");
    }

    #[test]
    fn test_empty_reports() {
        assert_eq!(groups_text(&[]), "No duplicates found.\n");
        assert_eq!(
            check_text(&ImportCheck::default(), &|_| None),
            "0 new, 0 already in the library, 0 repeated.\n"
        );
    }
}
