//! EPUB 2/3 reading with `rbook`: OPF metadata and cover (content reading
//! is in [`epub_content`](crate::epub_content)).

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use rbook::Epub;

use crate::{
    BookFormat, BookMetadata, BookRecord, Cover, Error, Isbn, Limits, MediaKind, Result,
    archive::Archive, metadata::parse_year,
};

/// An EPUB opened for reading.
pub struct EpubRecord {
    pub(crate) path: PathBuf,
    pub(crate) epub: Epub,
    /// Uncompressed size of each zip entry, by entry name.
    pub(crate) sizes: HashMap<String, u64>,
}

impl EpubRecord {
    /// Opens an EPUB with the default [`Limits`].
    ///
    /// # Errors
    ///
    /// See [`EpubRecord::open_with_limits`].
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with_limits(path, Limits::default())
    }

    /// Opens an EPUB.
    ///
    /// The zip directory is checked against `limits` first (entry count and
    /// declared sizes) because `rbook` reads entries without bounds.
    ///
    /// # Errors
    ///
    /// [`Error::Io`], [`Error::LimitExceeded`], or [`Error::Malformed`] when
    /// the zip or the OPF package cannot be parsed.
    pub fn open_with_limits(path: &Path, limits: Limits) -> Result<Self> {
        let archive = Archive::open(path, BookFormat::Epub, limits)?;
        if let Some(entry) = archive
            .entries()
            .iter()
            .find(|entry| entry.size > limits.max_entry_size)
        {
            return Err(Error::LimitExceeded {
                path: path.to_path_buf(),
                what: "entry size",
                actual: entry.size,
                max: limits.max_entry_size,
            });
        }
        let sizes = archive
            .entries()
            .iter()
            .map(|entry| (entry.name.clone(), entry.size))
            .collect();
        // The zip check above also guarantees `path` is a file: rbook would
        // otherwise happily open a directory (unpacked EPUB).
        drop(archive);
        let epub = Epub::options()
            .open(path)
            .map_err(|error| Error::malformed(path, error))?;
        Ok(Self {
            path: path.to_path_buf(),
            epub,
            sizes,
        })
    }

    /// The underlying `rbook` document, for the reader (spine, ToC, content).
    #[must_use]
    pub fn epub(&self) -> &Epub {
        &self.epub
    }

    fn series(&self) -> (Option<String>, Option<f32>) {
        let metadata = self.epub.metadata();
        // EPUB 3: <meta property="belongs-to-collection" id="c">Name</meta>
        //         <meta refines="#c" property="group-position">2</meta>
        let collection = metadata
            .by_property("belongs-to-collection")
            .find(|collection| {
                collection
                    .refinements()
                    .by_property("collection-type")
                    .next()
                    .is_none_or(|kind| kind.value() == "series")
            });
        if let Some(collection) = collection {
            let index = collection
                .refinements()
                .by_property("group-position")
                .next()
                .and_then(|position| position.value().trim().parse().ok());
            return (non_empty(collection.value()), index);
        }
        // EPUB 2 / calibre: <meta name="calibre:series" content="Name"/>
        let name = metadata.by_property("calibre:series").next();
        let index = metadata
            .by_property("calibre:series_index")
            .next()
            .and_then(|index| index.value().trim().parse().ok());
        (
            name.and_then(|name| non_empty(name.value())),
            index.filter(|_| name.is_some()),
        )
    }
}

impl BookRecord for EpubRecord {
    fn path(&self) -> &Path {
        &self.path
    }

    fn format(&self) -> BookFormat {
        BookFormat::Epub
    }

    fn media_kind(&self) -> MediaKind {
        MediaKind::Book
    }

    fn metadata(&self) -> Result<BookMetadata> {
        let metadata = self.epub.metadata();
        let (series, series_index) = self.series();

        // Prefer authors; fall back to every creator when none is marked `aut`.
        let creators: Vec<(String, bool)> = metadata
            .creators()
            .filter_map(|creator| {
                let is_author = creator
                    .main_role()
                    .is_none_or(|role| role.code().eq_ignore_ascii_case("aut"));
                non_empty(creator.value()).map(|name| (name, is_author))
            })
            .collect();
        let authors = if creators.iter().any(|(_, is_author)| *is_author) {
            creators
                .into_iter()
                .filter(|(_, is_author)| *is_author)
                .map(|(name, _)| name)
                .collect()
        } else {
            creators.into_iter().map(|(name, _)| name).collect()
        };

        Ok(BookMetadata {
            title: metadata.title().and_then(|title| non_empty(title.value())),
            authors,
            synopsis: metadata
                .description()
                .and_then(|description| non_empty(description.value())),
            isbn: metadata
                .identifiers()
                .find_map(|identifier| Isbn::parse(identifier.value()).ok()),
            language: metadata
                .language()
                .and_then(|language| non_empty(language.value())),
            publisher: metadata
                .publishers()
                .next()
                .and_then(|publisher| non_empty(publisher.value())),
            series,
            series_index,
            tags: metadata
                .tags()
                .filter_map(|tag| non_empty(tag.value()))
                .collect(),
            // EPUB 3: the only `dc:date`; EPUB 2: `opf:event="publication"`, else
            // the first undated-event one (rbook picks it).
            year: metadata
                .published_entry()
                .and_then(|date| parse_year(date.value())),
        })
    }

    /// The declared cover (EPUB 3 `cover-image`, EPUB 2 `<meta name="cover">`),
    /// else the first image of the manifest.
    fn cover(&self) -> Result<Option<Cover>> {
        let manifest = self.epub.manifest();
        let Some(entry) = manifest.cover_image().or_else(|| manifest.images().next()) else {
            return Ok(None);
        };
        let data = entry
            .read_bytes()
            .map_err(|error| Error::malformed(&self.path, error))?;
        Ok(Some(Cover {
            media_type: entry.media_type().to_owned(),
            data,
        }))
    }
}

impl std::fmt::Debug for EpubRecord {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EpubRecord")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

fn non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_non_empty_trims_and_drops_blank() {
        assert_eq!(non_empty("  Dune "), Some("Dune".to_owned()));
        assert_eq!(non_empty(" \n "), None);
    }
}
