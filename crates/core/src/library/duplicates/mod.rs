//! Duplicate finder over the whole library: books grouped by shared file
//! content, ISBN, or title + first author + volume + language without
//! comparing every pair, each copy rated, merges, dismissed pairs.

mod merge;
mod quality;
mod scan;

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

pub use merge::{MergeOthers, MergePlan};
pub use quality::{Quality, QualityReason};
use rayon::prelude::*;
use rusqlite::{Connection, OptionalExtension, params};
pub use scan::ScanStage;

use super::{
    Book, BookId, Library,
    import::{Duplicate, DuplicateReason, ImportFailure, from_i64, hash_file, walk_files},
    signature,
    store::read_book,
};
use crate::{BookFormat, Error, Limits, Result};

/// How sure the finder is that the books of a group are the same; ordered
/// from the weakest to the strongest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum Confidence {
    /// Books sharing an ISBN disagree on their volume number or page count:
    /// the ISBN is probably reused or wrong.
    Doubtful,
    /// Same normalised title, first author, volume number and language.
    SameMetadata,
    /// Same ISBN.
    SameIsbn,
    /// Same content in different files: most of the text in common, or the
    /// same pages (re-encoded or resized scans); see
    /// [`DuplicateGroup::similarity`].
    SameContent,
    /// Byte-identical files.
    ExactCopy,
}

/// One book of a [`DuplicateGroup`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DuplicateCopy {
    /// The book.
    pub book: Book,
    /// Page count of a comic.
    pub pages: Option<usize>,
    /// How good this copy is, with the reasons.
    pub quality: Quality,
}

/// Books that are probably the same.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DuplicateGroup {
    /// How sure the grouping is.
    pub confidence: Confidence,
    /// The copies, best quality first.
    pub copies: Vec<DuplicateCopy>,
    /// Lowest content similarity (0 to 1) among the content links of the
    /// group: the estimated share of common text of EPUBs, or of matching
    /// sampled pages of comics. `None` without content links.
    pub similarity: Option<f32>,
}

impl DuplicateGroup {
    /// The copy to keep: the best quality one (the oldest on a tie).
    #[must_use]
    pub fn recommended(&self) -> Option<BookId> {
        self.copies.first().map(|copy| copy.book.id)
    }
}

/// Result of [`Library::existing_copies`].
#[derive(Debug, Default)]
pub struct CopyCheck {
    /// Files identical to a file of the library
    /// ([`DuplicateReason::SameFile`]).
    pub copies: Vec<Duplicate>,
    /// Files the library does not have.
    pub new: Vec<PathBuf>,
    /// Files or folders that could not be read.
    pub failures: Vec<ImportFailure>,
}

impl Library {
    /// Finds the books that are probably the same, strongest groups first.
    ///
    /// Books are grouped when they share a file (same XXH3-128 hash), their
    /// content (text or pages, from the signatures computed at import or by
    /// [`Library::update_signatures`]), an ISBN, or a normalised title +
    /// first author + volume number + language, so comic volumes and
    /// translations stay apart. Pairs
    /// dismissed with [`Library::dismiss_duplicates`] are not linked again.
    /// The files of grouped books are then opened (in parallel, bounded by
    /// `limits`) to rate each copy; `progress(done, total)` follows that
    /// stage and is called from worker threads.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use exlibrust_core::{Library, Limits};
    ///
    /// let library = Library::open("/srv/books".as_ref())?;
    /// for group in library.find_duplicates(Limits::DEFAULT, &|_, _| {})? {
    ///     println!("{:?}: keep book {:?}", group.confidence, group.recommended());
    ///     for copy in &group.copies {
    ///         println!("  {} scores {}", copy.book.id, copy.quality.score);
    ///     }
    /// }
    /// # Ok::<(), exlibrust_core::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Database errors. Unreadable files lower the quality of their copy.
    pub fn find_duplicates(
        &self,
        limits: Limits,
        progress: &(dyn Fn(usize, usize) + Sync),
    ) -> Result<Vec<DuplicateGroup>> {
        let groups = candidate_groups(&self.connection)?;
        let mut books = Vec::new();
        for (members, ..) in &groups {
            for id in members {
                let book = read_book(&self.connection, &self.root, *id)?;
                let activity = quality::Activity {
                    progress: self.progress(*id)?.map(|progress| progress.fraction),
                    bookmarks: self.bookmarks(*id)?.len(),
                };
                books.push((book, activity));
            }
        }

        let total = books.len();
        let done = AtomicUsize::new(0);
        progress(0, total);
        let mut inspected: HashMap<BookId, DuplicateCopy> = books
            .into_par_iter()
            .map(|(book, activity)| {
                let inspection = quality::inspect(&book, &activity, limits);
                progress(done.fetch_add(1, Ordering::Relaxed) + 1, total);
                let copy = DuplicateCopy {
                    book,
                    pages: inspection.pages,
                    quality: inspection.quality,
                };
                (copy.book.id, copy)
            })
            .collect();

        let mut found: Vec<DuplicateGroup> = groups
            .into_iter()
            .map(|(members, confidence, similarity)| {
                let mut copies: Vec<DuplicateCopy> = members
                    .iter()
                    .filter_map(|id| inspected.remove(id))
                    .collect();
                copies.sort_by(|left, right| {
                    right
                        .quality
                        .score
                        .cmp(&left.quality.score)
                        .then(left.book.id.cmp(&right.book.id))
                });
                let confidence = if confidence <= Confidence::SameIsbn && isbn_conflict(&copies) {
                    Confidence::Doubtful
                } else {
                    confidence
                };
                DuplicateGroup {
                    confidence,
                    copies,
                    similarity,
                }
            })
            .collect();
        found.sort_by_key(|group| {
            let oldest = group.copies.iter().map(|copy| copy.book.id).min();
            (std::cmp::Reverse(group.confidence), oldest)
        });
        log::info!("found {} groups of duplicates", found.len());
        Ok(found)
    }

    /// Marks every pair of `books` as "not duplicates":
    /// [`Library::find_duplicates`] never links them again. Returns the
    /// number of pairs added.
    ///
    /// # Errors
    ///
    /// [`Error::BookNotFound`], database errors (nothing is changed).
    pub fn dismiss_duplicates(&mut self, books: &[BookId]) -> Result<usize> {
        let transaction = self.connection.transaction()?;
        let mut added = 0;
        for (first, second) in pairs(books) {
            for id in [first, second] {
                transaction
                    .query_row("SELECT 1 FROM books WHERE id = ?1", [id.0], |_| Ok(()))
                    .optional()?
                    .ok_or(Error::BookNotFound(id.0))?;
            }
            added += transaction.execute(
                "INSERT OR IGNORE INTO not_duplicates (book_a, book_b) VALUES (?1, ?2)",
                params![first.0, second.0],
            )?;
        }
        transaction.commit()?;
        Ok(added)
    }

    /// Undoes [`Library::dismiss_duplicates`] for every pair of `books`.
    /// Returns the number of pairs removed.
    ///
    /// # Errors
    ///
    /// Database errors.
    pub fn undismiss_duplicates(&mut self, books: &[BookId]) -> Result<usize> {
        let transaction = self.connection.transaction()?;
        let mut removed = 0;
        for (first, second) in pairs(books) {
            removed += transaction.execute(
                "DELETE FROM not_duplicates WHERE book_a = ?1 AND book_b = ?2",
                params![first.0, second.0],
            )?;
        }
        transaction.commit()?;
        Ok(removed)
    }

    /// Checks files and folders (walked like [`Library::import`]) against
    /// the library without importing them: which ones it already holds,
    /// byte for byte. Only files whose size matches a library file are
    /// hashed.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use exlibrust_core::Library;
    ///
    /// let library = Library::open("/srv/books".as_ref())?;
    /// let check = library.existing_copies(&["/media/usb/books".into()])?;
    /// for copy in &check.copies {
    ///     println!("{} is already book {}", copy.path.display(), copy.existing);
    /// }
    /// println!("{} new files", check.new.len());
    /// # Ok::<(), exlibrust_core::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Database errors; unreadable files are listed in
    /// [`CopyCheck::failures`].
    pub fn existing_copies(&self, inputs: &[PathBuf]) -> Result<CopyCheck> {
        let mut check = CopyCheck::default();
        let files = walk_files(
            inputs,
            |path| BookFormat::from_path(path).is_ok(),
            &mut check.failures,
        );
        let sizes: HashSet<u64> = self
            .connection
            .prepare("SELECT DISTINCT size FROM files")?
            .query_map([], |row| row.get(0).map(from_i64))?
            .collect::<rusqlite::Result<_>>()?;
        let hashed: Vec<(PathBuf, Result<Option<String>>)> = files
            .into_par_iter()
            .map(|path| {
                let hash = fs::metadata(&path)
                    .map_err(Error::from)
                    .and_then(|metadata| {
                        if sizes.contains(&metadata.len()) {
                            hash_file(&path).map(Some)
                        } else {
                            Ok(None)
                        }
                    });
                (path, hash)
            })
            .collect();
        let mut by_hash = self
            .connection
            .prepare("SELECT book_id FROM files WHERE hash = ?1 ORDER BY book_id LIMIT 1")?;
        for (path, hash) in hashed {
            match hash {
                Ok(Some(hash)) => {
                    let existing: Option<i64> =
                        by_hash.query_row([&hash], |row| row.get(0)).optional()?;
                    match existing {
                        Some(id) => check.copies.push(Duplicate {
                            path,
                            existing: BookId(id),
                            reason: DuplicateReason::SameFile,
                        }),
                        None => check.new.push(path),
                    }
                }
                Ok(None) => check.new.push(path),
                Err(error) => check.failures.push(ImportFailure { path, error }),
            }
        }
        Ok(check)
    }
}

/// Every pair of distinct books, smaller id first, each pair once.
fn pairs(books: &[BookId]) -> Vec<(BookId, BookId)> {
    let mut ids = books.to_vec();
    ids.sort_unstable();
    ids.dedup();
    let mut found = Vec::new();
    for (index, first) in ids.iter().enumerate() {
        for second in &ids[index + 1..] {
            found.push((*first, *second));
        }
    }
    found
}

/// Two copies sharing an ISBN that disagree on the volume number or the
/// page count.
fn isbn_conflict(copies: &[DuplicateCopy]) -> bool {
    fn differ<T: PartialEq>(first: Option<T>, second: Option<T>) -> bool {
        matches!((first, second), (Some(first), Some(second)) if first != second)
    }
    copies.iter().enumerate().any(|(index, first)| {
        copies[index + 1..].iter().any(|second| {
            let (left, right) = (&first.book.metadata, &second.book.metadata);
            left.isbn.is_some()
                && left.isbn == right.isbn
                && (differ(left.series_index, right.series_index)
                    || differ(first.pages, second.pages))
        })
    })
}

/// Books sharing a key, with the confidence such a link gives.
type KeyGroup = (Confidence, Vec<BookId>);

/// A group of books, its confidence and its lowest content similarity.
type Candidate = (Vec<BookId>, Confidence, Option<f32>);

/// Groups of books linked by a shared hash, content, ISBN or metadata key,
/// with their confidence; dismissed pairs are not linked.
fn candidate_groups(connection: &Connection) -> Result<Vec<Candidate>> {
    let dismissed: HashSet<(BookId, BookId)> = connection
        .prepare("SELECT book_a, book_b FROM not_duplicates")?
        .query_map([], |row| Ok((BookId(row.get(0)?), BookId(row.get(1)?))))?
        .collect::<rusqlite::Result<_>>()?;

    let mut keyed: Vec<KeyGroup> = Vec::new();
    let by_hash = keyed_ids(
        connection,
        "SELECT hash, book_id FROM files WHERE hash IN
           (SELECT hash FROM files GROUP BY hash HAVING count(DISTINCT book_id) > 1)
         ORDER BY book_id",
    )?;
    keyed.extend(
        by_hash
            .into_values()
            .map(|ids| (Confidence::ExactCopy, ids)),
    );
    let by_isbn = keyed_ids(
        connection,
        "SELECT isbn, id FROM books WHERE isbn IN
           (SELECT isbn FROM books WHERE isbn IS NOT NULL GROUP BY isbn HAVING count(*) > 1)
         ORDER BY id",
    )?;
    keyed.extend(by_isbn.into_values().map(|ids| (Confidence::SameIsbn, ids)));
    let content = signature::content_links(connection)?;
    keyed.extend(
        content
            .iter()
            .map(|(first, second, _)| (Confidence::SameContent, vec![*first, *second])),
    );

    let mut by_metadata: HashMap<(String, Option<u32>, String), Vec<BookId>> = HashMap::new();
    let mut statement = connection.prepare(
        "SELECT id, match_key, series_index, language FROM books
          WHERE match_key IS NOT NULL ORDER BY id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            BookId(row.get(0)?),
            row.get::<_, String>(1)?,
            row.get::<_, Option<f64>>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })?;
    for row in rows {
        let (id, key, volume, language) = row?;
        let volume = volume.map(|volume| super::store::to_f32(volume).to_bits());
        by_metadata
            .entry((key, volume, primary_language(language.as_deref())))
            .or_default()
            .push(id);
    }
    keyed.extend(
        by_metadata
            .into_values()
            .filter(|ids| ids.len() > 1)
            .map(|ids| (Confidence::SameMetadata, ids)),
    );
    Ok(group_books(&keyed, &dismissed)
        .into_iter()
        .map(|(members, confidence)| {
            let similarity = content
                .iter()
                .filter(|(first, second, _)| members.contains(first) && members.contains(second))
                .filter(|(first, second, _)| !dismissed.contains(&(*first, *second)))
                .map(|(_, _, similarity)| *similarity)
                .reduce(f32::min);
            (members, confidence, similarity)
        })
        .collect())
}

/// `(key, book id)` rows gathered by key, each book once.
fn keyed_ids(connection: &Connection, sql: &str) -> Result<HashMap<String, Vec<BookId>>> {
    let mut grouped: HashMap<String, Vec<BookId>> = HashMap::new();
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, BookId(row.get(1)?)))
    })?;
    for row in rows {
        let (key, id) = row?;
        let ids = grouped.entry(key).or_default();
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    grouped.retain(|_, ids| ids.len() > 1);
    Ok(grouped)
}

/// Primary language subtag, lowercase (`en-GB` → `en`); empty if unknown.
fn primary_language(language: Option<&str>) -> String {
    language
        .and_then(|language| language.split(['-', '_']).next())
        .map(|primary| primary.trim().to_lowercase())
        .unwrap_or_default()
}

/// Joins key groups sharing books into groups. A group's confidence is the
/// strongest link level that still connects all its books on its own.
fn group_books(
    keyed: &[KeyGroup],
    dismissed: &HashSet<(BookId, BookId)>,
) -> Vec<(Vec<BookId>, Confidence)> {
    let mut links: Vec<(BookId, BookId, Confidence)> = Vec::new();
    for (level, members) in keyed {
        let Some((first, rest)) = members.split_first() else {
            continue;
        };
        let pairs = pairs(members);
        if pairs.iter().any(|pair| dismissed.contains(pair)) {
            links.extend(
                pairs
                    .into_iter()
                    .filter(|pair| !dismissed.contains(pair))
                    .map(|(left, right)| (left, right, *level)),
            );
        } else {
            links.extend(rest.iter().map(|other| (*first, *other, *level)));
        }
    }

    let levels = [
        Confidence::ExactCopy,
        Confidence::SameContent,
        Confidence::SameIsbn,
    ];
    let mut strict: Vec<(Confidence, Forest)> = levels
        .iter()
        .map(|level| {
            let mut forest = Forest::default();
            for (left, right, _) in links.iter().filter(|link| link.2 >= *level) {
                forest.union(*left, *right);
            }
            (*level, forest)
        })
        .collect();
    let mut all = Forest::default();
    for (left, right, _) in &links {
        all.union(*left, *right);
    }

    let mut components: HashMap<BookId, Vec<BookId>> = HashMap::new();
    let mut books: Vec<BookId> = links
        .iter()
        .flat_map(|(left, right, _)| [*left, *right])
        .collect();
    books.sort_unstable();
    books.dedup();
    for book in books {
        components.entry(all.root(book)).or_default().push(book);
    }
    let mut groups: Vec<(Vec<BookId>, Confidence)> = components
        .into_values()
        .filter(|members| members.len() > 1)
        .map(|members| {
            let mut confidence = Confidence::SameMetadata;
            for (level, forest) in &mut strict {
                let roots: HashSet<BookId> =
                    members.iter().map(|member| forest.root(*member)).collect();
                if roots.len() == 1 {
                    confidence = *level;
                    break;
                }
            }
            (members, confidence)
        })
        .collect();
    groups.sort_by_key(|(members, _)| members[0]);
    groups
}

/// Union-find over book ids; the smallest id is a set's root.
#[derive(Default)]
struct Forest {
    parent: HashMap<BookId, BookId>,
}

impl Forest {
    fn root(&mut self, book: BookId) -> BookId {
        let mut current = book;
        while let Some(parent) = self.parent.get(&current).copied() {
            let grandparent = self.parent.get(&parent).copied().unwrap_or(parent);
            self.parent.insert(current, grandparent);
            current = grandparent;
        }
        current
    }

    fn union(&mut self, left: BookId, right: BookId) {
        let (left, right) = (self.root(left), self.root(right));
        if left != right {
            self.parent.insert(left.max(right), left.min(right));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(values: &[i64]) -> Vec<BookId> {
        values.iter().copied().map(BookId).collect()
    }

    #[test]
    fn test_group_books_joins_keys_sharing_a_book() {
        let keyed = [
            (Confidence::ExactCopy, ids(&[1, 2])),
            (Confidence::SameMetadata, ids(&[2, 3])),
            (Confidence::SameIsbn, ids(&[5, 6, 7])),
            (Confidence::SameMetadata, ids(&[6, 7])),
        ];
        assert_eq!(
            group_books(&keyed, &HashSet::new()),
            [
                (ids(&[1, 2, 3]), Confidence::SameMetadata),
                (ids(&[5, 6, 7]), Confidence::SameIsbn),
            ]
        );
    }

    #[test]
    fn test_group_books_takes_the_strongest_level_connecting_the_group() {
        let keyed = [
            (Confidence::ExactCopy, ids(&[1, 2])),
            (Confidence::ExactCopy, ids(&[2, 3])),
            (Confidence::SameMetadata, ids(&[1, 3])),
        ];
        assert_eq!(
            group_books(&keyed, &HashSet::new()),
            [(ids(&[1, 2, 3]), Confidence::ExactCopy)]
        );
    }

    #[test]
    fn test_group_books_skips_dismissed_pairs() {
        let dismissed: HashSet<(BookId, BookId)> = [(BookId(1), BookId(2))].into();
        let keyed = [(Confidence::SameIsbn, ids(&[1, 2]))];
        assert!(group_books(&keyed, &dismissed).is_empty());

        // A third book still links both: the group stays, without the
        // dismissed link.
        let keyed = [(Confidence::SameIsbn, ids(&[1, 2, 3]))];
        assert_eq!(
            group_books(&keyed, &dismissed),
            [(ids(&[1, 2, 3]), Confidence::SameIsbn)]
        );
    }

    #[test]
    fn test_forest_roots_are_the_smallest_ids() {
        let mut forest = Forest::default();
        forest.union(BookId(9), BookId(4));
        forest.union(BookId(4), BookId(7));
        forest.union(BookId(2), BookId(9));
        for book in [2, 4, 7, 9] {
            assert_eq!(forest.root(BookId(book)), BookId(2));
        }
        assert_eq!(forest.root(BookId(5)), BookId(5));
    }

    #[test]
    fn test_pairs_are_ordered_and_unique() {
        assert_eq!(
            pairs(&ids(&[3, 1, 3, 2])),
            [
                (BookId(1), BookId(2)),
                (BookId(1), BookId(3)),
                (BookId(2), BookId(3)),
            ]
        );
        assert!(pairs(&ids(&[4])).is_empty());
    }

    #[test]
    fn test_primary_language_ignores_region_and_case() {
        assert_eq!(primary_language(Some("en-GB")), "en");
        assert_eq!(primary_language(Some("PT_br")), "pt");
        assert_eq!(primary_language(None), "");
    }
}
