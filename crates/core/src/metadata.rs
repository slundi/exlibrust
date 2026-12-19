//! Book metadata model shared by format readers, the library and providers.

use crate::Isbn;

/// What a book is, used to pick suitable online providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MediaKind {
    /// Prose e-book (novel, essay…).
    #[default]
    Book,
    /// Western comic / BD.
    Comic,
    /// Manga, manhwa, manhua.
    Manga,
}

/// Descriptive metadata of a book. Every field is optional: sources (OPF,
/// `ComicInfo.xml`, online databases) rarely provide all of them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BookMetadata {
    /// Title of the book.
    pub title: Option<String>,
    /// Authors in display order.
    pub authors: Vec<String>,
    /// Synopsis / description (calibre calls it "comments").
    pub synopsis: Option<String>,
    /// ISBN, normalised to ISBN-13.
    pub isbn: Option<Isbn>,
    /// BCP 47 language tag (e.g. `en`, `fr`, `ja`).
    pub language: Option<String>,
    /// Publisher name.
    pub publisher: Option<String>,
    /// Series name.
    pub series: Option<String>,
    /// Position in the series (fractional for specials, e.g. `1.5`).
    pub series_index: Option<f32>,
    /// Free-form tags / genres.
    pub tags: Vec<String>,
}

impl BookMetadata {
    /// Fills every empty field of `self` with the value from `other`.
    ///
    /// Fields already set are kept: call it in priority order, e.g. user
    /// edits, then embedded OPF, then online matches.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::BookMetadata;
    ///
    /// let mut local = BookMetadata { title: Some("Dune".into()), ..Default::default() };
    /// let online = BookMetadata {
    ///     title: Some("Dune (Deluxe)".into()),
    ///     authors: vec!["Frank Herbert".into()],
    ///     ..Default::default()
    /// };
    /// local.fill_missing_from(online);
    /// assert_eq!(local.title.as_deref(), Some("Dune"));
    /// assert_eq!(local.authors, ["Frank Herbert"]);
    /// ```
    pub fn fill_missing_from(&mut self, other: Self) {
        fn fill<T>(target: &mut Option<T>, source: Option<T>) {
            if target.is_none() {
                *target = source;
            }
        }
        fn fill_vec<T>(target: &mut Vec<T>, source: Vec<T>) {
            if target.is_empty() {
                *target = source;
            }
        }
        fill(&mut self.title, other.title);
        fill_vec(&mut self.authors, other.authors);
        fill(&mut self.synopsis, other.synopsis);
        fill(&mut self.isbn, other.isbn);
        fill(&mut self.language, other.language);
        fill(&mut self.publisher, other.publisher);
        fill(&mut self.series, other.series);
        fill(&mut self.series_index, other.series_index);
        fill_vec(&mut self.tags, other.tags);
    }
}

/// A cover image as raw encoded bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cover {
    /// MIME type of `data` (e.g. `image/jpeg`).
    pub media_type: String,
    /// Encoded image bytes.
    pub data: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> BookMetadata {
        BookMetadata {
            title: Some("Title".into()),
            authors: vec!["Author".into()],
            synopsis: Some("Synopsis".into()),
            isbn: Some(Isbn::parse("9780306406157").unwrap()),
            language: Some("en".into()),
            publisher: Some("Publisher".into()),
            series: Some("Series".into()),
            series_index: Some(2.0),
            tags: vec!["tag".into()],
        }
    }

    #[test]
    fn test_fill_missing_from_fills_every_empty_field() {
        let mut metadata = BookMetadata::default();
        metadata.fill_missing_from(full());
        assert_eq!(metadata, full());
    }

    #[test]
    fn test_fill_missing_from_keeps_existing_values() {
        let mut metadata = full();
        metadata.fill_missing_from(BookMetadata {
            title: Some("Other".into()),
            authors: vec!["Other".into()],
            tags: vec!["other".into()],
            ..Default::default()
        });
        assert_eq!(metadata, full());
    }

    #[test]
    fn test_media_kind_defaults_to_book() {
        assert_eq!(MediaKind::default(), MediaKind::Book);
    }
}
