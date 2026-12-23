//! Reading EPUB content: reading order, table of contents, chapters as
//! [`Document`]s, resources (images) and full-text search.

use rbook::epub::rewrite::{EpubRewriteOptions, PathRewrite};

use crate::{Document, EpubRecord, Error, Result, xhtml};

/// One document of the reading order (a spine item).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Chapter {
    /// Root-relative location inside the EPUB (e.g. `/OEBPS/c1.xhtml`).
    pub href: String,
    /// Label of the first table-of-contents entry pointing to it.
    pub title: Option<String>,
    /// Uncompressed size in bytes (weights progress estimates).
    pub size: u64,
}

/// One entry of the table of contents (EPUB 3 `nav`, else EPUB 2 NCX).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TocEntry {
    /// Text shown in the table of contents.
    pub label: String,
    /// Nesting level, 0 for top-level entries.
    pub depth: usize,
    /// Index in [`EpubRecord::chapters`] of the target, if it is in the
    /// reading order.
    pub chapter: Option<usize>,
    /// Element id targeted inside the chapter (see [`Document::anchor`]).
    pub fragment: Option<String>,
}

/// A match of [`EpubRecord::search`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SearchHit {
    /// Index in [`EpubRecord::chapters`].
    pub chapter: usize,
    /// Index of the block in the chapter's [`Document`].
    pub block: usize,
    /// Text around the match.
    pub snippet: String,
}

impl EpubRecord {
    /// Chapters in reading order: the linear spine items (all of them when
    /// none is marked linear).
    #[must_use]
    pub fn chapters(&self) -> Vec<Chapter> {
        let toc = self.toc_targets();
        self.spine_hrefs()
            .into_iter()
            .map(|(href, size)| Chapter {
                title: toc
                    .iter()
                    .find(|(_, _, path, _)| path.as_deref() == Some(href.as_str()))
                    .map(|(label, ..)| label.clone()),
                href,
                size,
            })
            .collect()
    }

    /// Flattened table of contents, in document order.
    #[must_use]
    pub fn toc(&self) -> Vec<TocEntry> {
        let spine = self.spine_hrefs();
        self.toc_targets()
            .into_iter()
            .map(|(label, depth, path, fragment)| TocEntry {
                chapter: path.and_then(|path| spine.iter().position(|(href, _)| *href == path)),
                label,
                depth,
                fragment,
            })
            .collect()
    }

    /// Parses chapter `index` (paths inside are made root-relative, so image
    /// sources and links can be passed to [`EpubRecord::read_resource`]).
    ///
    /// # Errors
    ///
    /// [`Error::PageOutOfRange`] for a bad index, [`Error::Malformed`] when
    /// the document cannot be read from the archive. Malformed XHTML is not
    /// an error: see [`Document::truncated`].
    pub fn read_chapter(&self, index: usize) -> Result<Document> {
        let spine = self.spine_hrefs();
        let (href, _) = spine.get(index).ok_or(Error::PageOutOfRange {
            index,
            count: spine.len(),
        })?;
        let rewrite = EpubRewriteOptions::new().rewrite_paths(PathRewrite::root_relative());
        let content = self
            .epub
            .read_resource_str_with(href.as_str(), &rewrite)
            .map_err(|error| Error::malformed(&self.path, error))?;
        Ok(xhtml::parse(&content))
    }

    /// Reads a resource (image…) by root-relative href; a `#fragment` or
    /// `?query` is ignored.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] when the resource is missing or unreadable.
    pub fn read_resource(&self, href: &str) -> Result<Vec<u8>> {
        let path = href.split(['#', '?']).next().unwrap_or_default();
        self.epub
            .read_resource_bytes(path)
            .map_err(|error| Error::malformed(&self.path, format!("{path}: {error}")))
    }

    /// Searches every chapter, ignoring case and Latin accents; stops after
    /// `limit` hits. Unreadable chapters are logged and skipped.
    ///
    /// # Errors
    ///
    /// None at the moment; the `Result` leaves room for I/O failures.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        let mut hits = Vec::new();
        for chapter in 0..self.spine_hrefs().len() {
            let document = match self.read_chapter(chapter) {
                Ok(document) => document,
                Err(error) => {
                    log::warn!("search skips chapter {chapter}: {error}");
                    continue;
                }
            };
            for found in document.find(query) {
                if hits.len() >= limit {
                    return Ok(hits);
                }
                hits.push(SearchHit {
                    chapter,
                    block: found.block,
                    snippet: found.snippet,
                });
            }
        }
        Ok(hits)
    }

    /// Root-relative href and uncompressed size of each chapter.
    fn spine_hrefs(&self) -> Vec<(String, u64)> {
        let spine = self.epub.spine();
        let entries: Vec<_> = spine.iter().collect();
        let linear: Vec<_> = entries.iter().filter(|entry| entry.is_linear()).collect();
        let chosen: Vec<_> = if linear.is_empty() {
            entries.iter().collect()
        } else {
            linear
        };
        chosen
            .into_iter()
            .filter_map(|entry| {
                let href = entry.manifest_entry()?.href();
                let path = href.path();
                let entry_name = path.decode();
                let size = self
                    .sizes
                    .get(entry_name.trim_start_matches('/'))
                    .copied()
                    .unwrap_or(0);
                Some((path.as_str().to_owned(), size))
            })
            .collect()
    }

    /// `(label, depth, target path, fragment)` of every ToC entry.
    fn toc_targets(&self) -> Vec<(String, usize, Option<String>, Option<String>)> {
        let toc = self.epub.toc();
        let Some(root) = toc.contents() else {
            return Vec::new();
        };
        root.flatten()
            .filter(|entry| !entry.label().trim().is_empty())
            .map(|entry| {
                let href = entry.href();
                (
                    entry
                        .label()
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" "),
                    entry.depth().saturating_sub(1),
                    href.map(|href| href.path().as_str().to_owned()),
                    href.and_then(|href| href.fragment())
                        .filter(|fragment| !fragment.is_empty())
                        .map(str::to_owned),
                )
            })
            .collect()
    }
}

/// Fraction of the book read (0.0–1.0) at `within` (0.0–1.0) of `chapter`,
/// chapters weighted by size (equally when sizes are unknown).
///
/// # Examples
///
/// ```
/// use exlibrust_core::epub_content::{Chapter, reading_fraction};
///
/// let chapter = |size| Chapter { href: String::new(), title: None, size };
/// let chapters = [chapter(100), chapter(300)];
/// assert_eq!(reading_fraction(&chapters, 1, 0.5), 0.625);
/// ```
#[must_use]
pub fn reading_fraction(chapters: &[Chapter], chapter: usize, within: f32) -> f32 {
    if chapters.is_empty() {
        return 0.0;
    }
    let within = f64::from(within.clamp(0.0, 1.0));
    let chapter = chapter.min(chapters.len() - 1);
    let total: u64 = chapters.iter().map(|entry| entry.size).sum();
    #[allow(clippy::cast_precision_loss)] // sizes and counts far below 2^52
    let fraction = if total == 0 {
        (chapter as f64 + within) / chapters.len() as f64
    } else {
        let before: u64 = chapters[..chapter].iter().map(|entry| entry.size).sum();
        (before as f64 + chapters[chapter].size as f64 * within) / total as f64
    };
    #[allow(clippy::cast_possible_truncation)] // a fraction in 0..=1
    let fraction = fraction.clamp(0.0, 1.0) as f32;
    fraction
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(size: u64) -> Chapter {
        Chapter {
            href: String::new(),
            title: None,
            size,
        }
    }

    #[test]
    fn test_reading_fraction_weights_by_size() {
        let chapters = [chapter(100), chapter(300)];
        assert!((reading_fraction(&chapters, 0, 0.0)).abs() < f32::EPSILON);
        assert!((reading_fraction(&chapters, 0, 1.0) - 0.25).abs() < f32::EPSILON);
        assert!((reading_fraction(&chapters, 1, 1.0) - 1.0).abs() < f32::EPSILON);
        assert!(
            (reading_fraction(&chapters, 9, 2.0) - 1.0).abs() < f32::EPSILON,
            "clamped"
        );
    }

    #[test]
    fn test_reading_fraction_without_sizes_counts_chapters() {
        let chapters = [chapter(0), chapter(0), chapter(0), chapter(0)];
        assert!((reading_fraction(&chapters, 2, 0.0) - 0.5).abs() < f32::EPSILON);
        assert!(reading_fraction(&[], 3, 0.5).abs() < f32::EPSILON);
    }
}
