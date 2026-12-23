//! Quality of one copy in a duplicate group: a score and the reasons for
//! it, read from the catalogue and from the file itself.

use std::io::Cursor;

use crate::{
    AnyRecord, Book, BookFormat, BookRecord, ComicRecord, EpubRecord, FieldSet, Limits,
    open_with_limits,
};

/// Comic pages decoded to estimate the page resolution.
const SAMPLED_PAGES: usize = 5;

/// Something that makes a copy better or worse than another.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(tag = "reason", rename_all = "snake_case")
)]
pub enum QualityReason {
    /// Metadata fields filled (of title, authors, synopsis, ISBN, language,
    /// publisher, series, tags and year), and how many of them are locked
    /// (edited by the user).
    Metadata {
        /// Fields with a value.
        filled: usize,
        /// Filled fields that are locked.
        locked: usize,
    },
    /// The file has a cover image of this size, in pixels.
    Cover {
        /// Width.
        width: u32,
        /// Height.
        height: u32,
    },
    /// The file has no readable cover image.
    NoCover,
    /// Median resolution of a sample of comic pages, in pixels.
    PageResolution {
        /// Width.
        width: u32,
        /// Height.
        height: u32,
    },
    /// Container format, with the EPUB major version.
    Format {
        /// Format of the file.
        format: BookFormat,
        /// EPUB version (2 or 3), `None` for comics or when unknown.
        epub_version: Option<u16>,
    },
    /// Entries in the table of contents of an EPUB (0: none).
    TableOfContents {
        /// Number of entries, nested ones included.
        entries: usize,
    },
    /// EPUB chapters that cannot be read or parse only partly.
    BrokenChapters {
        /// Broken chapters.
        broken: usize,
        /// Chapters in the reading order.
        total: usize,
    },
    /// No file of the book is on disk.
    MissingFile,
    /// The file cannot be opened.
    Unreadable {
        /// Why.
        message: String,
    },
    /// The book has a reading position.
    ReadingProgress {
        /// Share read, from 0 to 1.
        fraction: f32,
    },
    /// The book has bookmarks.
    Bookmarks {
        /// How many.
        count: usize,
    },
}

impl QualityReason {
    /// Points this reason adds to (or removes from) a copy's score. A
    /// missing or unreadable file outweighs everything else.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::{BookFormat, QualityReason};
    ///
    /// let epub3 = QualityReason::Format { format: BookFormat::Epub, epub_version: Some(3) };
    /// let epub2 = QualityReason::Format { format: BookFormat::Epub, epub_version: Some(2) };
    /// assert!(epub3.points() > epub2.points());
    /// assert!(QualityReason::MissingFile.points() < 0);
    /// ```
    #[must_use]
    pub fn points(&self) -> i32 {
        match self {
            Self::Metadata { filled, locked } => 2 * count(*filled) + 2 * count(*locked),
            Self::Cover { width, height } => {
                let longest = (*width).max(*height).min(2000);
                2 + i32::try_from(longest / 250).unwrap_or(0)
            }
            Self::NoCover => -5,
            Self::PageResolution { width, height } => {
                let area = (u64::from(*width) * u64::from(*height)).min(4_000_000);
                i32::try_from(area / 250_000).unwrap_or(0)
            }
            Self::Format {
                format,
                epub_version,
            } => match format {
                BookFormat::Epub if epub_version.is_some_and(|version| version >= 3) => 4,
                BookFormat::Epub | BookFormat::Cb7 => 2,
                BookFormat::Cbz => 3,
                BookFormat::Cbr => 1,
            },
            Self::TableOfContents { entries } => {
                if *entries > 0 {
                    3
                } else {
                    0
                }
            }
            Self::BrokenChapters { broken, .. } => -3 * count((*broken).min(5)),
            Self::MissingFile => -50,
            Self::Unreadable { .. } => -30,
            Self::ReadingProgress { .. } => 3,
            Self::Bookmarks { count: bookmarks } => count((*bookmarks).min(3)),
        }
    }
}

/// A copy's score and what it is made of.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Quality {
    /// Sum of the [points](QualityReason::points) of the reasons; higher is
    /// better.
    pub score: i32,
    /// Why.
    pub reasons: Vec<QualityReason>,
}

impl From<Vec<QualityReason>> for Quality {
    fn from(reasons: Vec<QualityReason>) -> Self {
        Self {
            score: reasons.iter().map(QualityReason::points).sum(),
            reasons,
        }
    }
}

/// Reading state of a book, from the catalogue.
pub(super) struct Activity {
    pub(super) progress: Option<f32>,
    pub(super) bookmarks: usize,
}

/// What [`inspect`] learnt about a copy.
pub(super) struct Inspection {
    pub(super) quality: Quality,
    pub(super) pages: Option<usize>,
}

/// Rates a book from its catalogue entry and its first file on disk.
pub(super) fn inspect(book: &Book, activity: &Activity, limits: Limits) -> Inspection {
    let mut reasons = vec![metadata(book)];
    let mut pages = None;
    match book.files.iter().find(|file| file.path.is_file()) {
        None => reasons.push(QualityReason::MissingFile),
        Some(file) => match open_with_limits(&file.path, limits) {
            Err(error) => reasons.push(QualityReason::Unreadable {
                message: error.to_string(),
            }),
            Ok(record) => {
                reasons.push(cover(&record));
                match &record {
                    AnyRecord::Epub(epub) => reasons.extend(epub_reasons(epub)),
                    AnyRecord::Comic(comic) => {
                        pages = Some(comic.page_count());
                        reasons.push(QualityReason::Format {
                            format: comic.format(),
                            epub_version: None,
                        });
                        reasons.extend(page_resolution(comic));
                    }
                }
            }
        },
    }
    if let Some(fraction) = activity.progress {
        reasons.push(QualityReason::ReadingProgress { fraction });
    }
    if activity.bookmarks > 0 {
        reasons.push(QualityReason::Bookmarks {
            count: activity.bookmarks,
        });
    }
    Inspection {
        quality: reasons.into(),
        pages,
    }
}

fn count(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX / 4)
}

fn metadata(book: &Book) -> QualityReason {
    let data = &book.metadata;
    let fields = [
        (data.title.is_some(), FieldSet::TITLE),
        (!data.authors.is_empty(), FieldSet::AUTHORS),
        (data.synopsis.is_some(), FieldSet::SYNOPSIS),
        (data.isbn.is_some(), FieldSet::ISBN),
        (data.language.is_some(), FieldSet::LANGUAGE),
        (data.publisher.is_some(), FieldSet::PUBLISHER),
        (data.series.is_some(), FieldSet::SERIES),
        (!data.tags.is_empty(), FieldSet::TAGS),
        (data.year.is_some(), FieldSet::YEAR),
    ];
    let filled = fields.iter().filter(|(present, _)| *present);
    QualityReason::Metadata {
        filled: filled.clone().count(),
        locked: filled
            .filter(|(_, field)| book.locked.contains(*field))
            .count(),
    }
}

fn cover(record: &AnyRecord) -> QualityReason {
    match record.cover() {
        Ok(Some(cover)) => dimensions(&cover.data)
            .map_or(QualityReason::NoCover, |(width, height)| {
                QualityReason::Cover { width, height }
            }),
        Ok(None) | Err(_) => QualityReason::NoCover,
    }
}

fn epub_reasons(epub: &EpubRecord) -> Vec<QualityReason> {
    let version = epub.epub().package().version();
    let total = epub.chapters().len();
    let broken = (0..total)
        .filter(|index| {
            epub.read_chapter(*index)
                .map_or(true, |document| document.truncated)
        })
        .count();
    let mut reasons = vec![
        QualityReason::Format {
            format: BookFormat::Epub,
            epub_version: (version.is_epub2() || version.is_epub3())
                .then(|| version.version().major()),
        },
        QualityReason::TableOfContents {
            entries: epub.toc().len(),
        },
    ];
    if broken > 0 {
        reasons.push(QualityReason::BrokenChapters { broken, total });
    }
    reasons
}

/// Median size (by area) of a few pages spread through the comic.
fn page_resolution(comic: &ComicRecord) -> Option<QualityReason> {
    let mut sizes: Vec<(u32, u32)> = sample(comic.page_count())
        .into_iter()
        .filter_map(|index| comic.read_page(index).ok())
        .filter_map(|page| dimensions(&page.data))
        .collect();
    sizes.sort_by_key(|(width, height)| u64::from(*width) * u64::from(*height));
    sizes
        .get(sizes.len() / 2)
        .map(|(width, height)| QualityReason::PageResolution {
            width: *width,
            height: *height,
        })
}

/// Up to [`SAMPLED_PAGES`] page indexes evenly spread over `count` pages.
fn sample(count: usize) -> Vec<usize> {
    let mut indexes: Vec<usize> = (1..=SAMPLED_PAGES)
        .map(|step| step * count / (SAMPLED_PAGES + 1))
        .filter(|index| *index < count)
        .collect();
    indexes.dedup();
    indexes
}

/// Width and height from the image header, without decoding the pixels.
fn dimensions(data: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_points_favour_better_copies() {
        let format = |format, epub_version| QualityReason::Format {
            format,
            epub_version,
        };
        assert!(format(BookFormat::Cbz, None).points() > format(BookFormat::Cbr, None).points());
        assert!(
            format(BookFormat::Epub, Some(3)).points() > format(BookFormat::Epub, None).points()
        );
        let cover = |width, height| QualityReason::Cover { width, height };
        assert!(cover(1200, 1800).points() > cover(300, 450).points());
        assert_eq!(cover(9000, 9000).points(), cover(2000, 100).points());
        assert!(QualityReason::NoCover.points() < cover(10, 10).points());
        let pages = |width, height| QualityReason::PageResolution { width, height };
        assert!(pages(1600, 2400).points() > pages(800, 1200).points());
        assert_eq!(pages(8000, 8000).points(), 16);
    }

    #[test]
    fn test_points_of_content_and_activity() {
        assert_eq!(
            QualityReason::Metadata {
                filled: 5,
                locked: 2
            }
            .points(),
            14
        );
        assert_eq!(QualityReason::TableOfContents { entries: 0 }.points(), 0);
        assert_eq!(QualityReason::TableOfContents { entries: 9 }.points(), 3);
        assert_eq!(
            QualityReason::BrokenChapters {
                broken: 40,
                total: 50
            }
            .points(),
            -15
        );
        assert_eq!(QualityReason::Bookmarks { count: 10 }.points(), 3);
        assert_eq!(QualityReason::ReadingProgress { fraction: 0.5 }.points(), 3);
        assert!(
            QualityReason::Unreadable {
                message: String::new()
            }
            .points()
                > QualityReason::MissingFile.points()
        );
    }

    #[test]
    fn test_quality_sums_the_points() {
        let quality = Quality::from(vec![QualityReason::NoCover, QualityReason::MissingFile]);
        assert_eq!(quality.score, -55);
        assert_eq!(quality.reasons.len(), 2);
        assert_eq!(Quality::default().score, 0);
    }

    #[test]
    fn test_sample_spreads_pages() {
        assert_eq!(sample(0), Vec::<usize>::new());
        assert_eq!(sample(1), [0]);
        assert_eq!(sample(3), [0, 1, 2]);
        assert_eq!(sample(120), [20, 40, 60, 80, 100]);
    }

    #[test]
    fn test_dimensions_read_the_header_only() {
        assert_eq!(dimensions(b"not an image"), None);
    }
}
