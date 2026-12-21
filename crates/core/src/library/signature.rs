//! Content signatures for the duplicate finder, independent of the file
//! bytes: a MinHash of the whole text of an EPUB, perceptual hashes (dHash)
//! of three comic pages. Computed at import and stored in the catalogue;
//! similar books are found without comparing every pair.

use std::{
    collections::{HashMap, HashSet},
    sync::atomic::{AtomicUsize, Ordering},
};

use image::imageops::FilterType;
use rayon::prelude::*;
use rusqlite::{Connection, params};

use super::{BookId, Library, store::read_book, text::normalise};
use crate::{AnyRecord, BlockKind, ComicRecord, EpubRecord, Limits, Result, open_with_limits};

/// Algorithm version stored with each signature; older rows are recomputed
/// by [`Library::update_signatures`](super::Library::update_signatures).
pub(crate) const VERSION: i64 = 1;

/// Words per shingle (overlapping window).
const WINDOW: usize = 8;
/// Fewer words than this give no text signature (front matter, image books).
const MIN_WORDS: usize = 50;
/// MinHash values per signature.
const HASHES: usize = 128;
/// Locality-sensitive hashing: `BANDS` bands of `ROWS` values. Two books
/// sharing half their shingles become candidates with ~87 % probability.
const BANDS: usize = 32;
const ROWS: usize = HASHES / BANDS;
/// Lowest estimated share of common text linking two books.
const MIN_TEXT_SIMILARITY: f32 = 0.5;
/// Most differing bits for two page hashes to match.
const MAX_DISTANCE: u32 = 10;
/// Page hashes that must match (of cover, middle and last page).
const MIN_PAGE_MATCHES: usize = 2;

/// What a book's content looks like.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Signature {
    /// Page count of a comic.
    pub(crate) pages: Option<u32>,
    /// MinHash of the text, [`HASHES`] values.
    pub(crate) text: Option<Vec<u32>>,
    /// dHash of the cover, middle and last pages; 0 when unknown or flat.
    pub(crate) images: Option<[u64; 3]>,
}

impl Library {
    /// Computes the content signatures [`Library::find_duplicates`] compares
    /// for the books that have none (imported before signatures existed) or
    /// an outdated one. Imports compute them already. Files are read in
    /// parallel; `progress(done, total)` is called from worker threads.
    /// Returns the number of books signed.
    ///
    /// Books without a file on disk are skipped (tried again next time); an
    /// unreadable file gets an empty signature.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use exlibrust_core::{Library, Limits};
    ///
    /// let mut library = Library::open("/srv/books".as_ref())?;
    /// let signed = library.update_signatures(Limits::DEFAULT, &|done, total| {
    ///     eprintln!("{done}/{total}");
    /// })?;
    /// println!("{signed} books signed");
    /// # Ok::<(), exlibrust_core::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Database errors (nothing is stored then).
    pub fn update_signatures(
        &mut self,
        limits: Limits,
        progress: &(dyn Fn(usize, usize) + Sync),
    ) -> Result<usize> {
        let ids: Vec<BookId> = self
            .connection
            .prepare(
                "SELECT id FROM books b WHERE NOT EXISTS
                   (SELECT 1 FROM signatures s WHERE s.book_id = b.id AND s.version >= ?1)
                 ORDER BY id",
            )?
            .query_map([VERSION], |row| Ok(BookId(row.get(0)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut work = Vec::new();
        for id in ids {
            let book = read_book(&self.connection, &self.root, id)?;
            if let Some(file) = book.files.into_iter().find(|file| file.path.is_file()) {
                work.push((id, file.path));
            }
        }

        let total = work.len();
        let done = AtomicUsize::new(0);
        progress(0, total);
        let computed: Vec<(BookId, Signature)> = work
            .into_par_iter()
            .map(|(id, path)| {
                let signature = match open_with_limits(&path, limits) {
                    Ok(record) => compute(&record),
                    Err(error) => {
                        log::warn!("cannot sign {}: {error}", path.display());
                        Signature::default()
                    }
                };
                progress(done.fetch_add(1, Ordering::Relaxed) + 1, total);
                (id, signature)
            })
            .collect();

        let transaction = self.connection.transaction()?;
        for (id, signature) in &computed {
            store(&transaction, *id, signature)?;
        }
        transaction.commit()?;
        log::info!("computed {} content signatures", computed.len());
        Ok(computed.len())
    }
}

/// Computes the signature of an opened book. Never fails: unreadable parts
/// are left out.
pub(crate) fn compute(record: &AnyRecord) -> Signature {
    match record {
        AnyRecord::Epub(epub) => Signature {
            text: text_signature(epub),
            ..Signature::default()
        },
        AnyRecord::Comic(comic) => Signature {
            pages: u32::try_from(comic.page_count()).ok(),
            images: page_hashes(comic),
            ..Signature::default()
        },
    }
}

/// Stores (or replaces) the signature of a book.
pub(crate) fn store(connection: &Connection, id: BookId, signature: &Signature) -> Result<()> {
    let text: Option<Vec<u8>> = signature.text.as_ref().map(|values| {
        values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect()
    });
    let images: Option<Vec<u8>> = signature
        .images
        .map(|hashes| hashes.iter().flat_map(|hash| hash.to_le_bytes()).collect());
    connection.execute(
        "INSERT INTO signatures (book_id, version, pages, text, images) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (book_id) DO UPDATE SET version = excluded.version, pages = excluded.pages,
             text = excluded.text, images = excluded.images",
        params![id.0, VERSION, signature.pages, text, images],
    )?;
    Ok(())
}

/// Pairs of books with the same content, smaller id first, and their
/// estimated similarity (share of common text, or of matching pages).
pub(crate) fn content_links(connection: &Connection) -> Result<Vec<(BookId, BookId, f32)>> {
    let mut texts: Vec<(BookId, Vec<u32>)> = Vec::new();
    let mut comics: Vec<(BookId, u32, [u64; 3])> = Vec::new();
    let mut statement = connection.prepare(
        "SELECT book_id, pages, text, images FROM signatures
          WHERE text IS NOT NULL OR images IS NOT NULL ORDER BY book_id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            BookId(row.get(0)?),
            row.get::<_, Option<u32>>(1)?,
            row.get::<_, Option<Vec<u8>>>(2)?,
            row.get::<_, Option<Vec<u8>>>(3)?,
        ))
    })?;
    for row in rows {
        let (id, pages, text, images) = row?;
        if let Some(values) = text.as_deref().and_then(decode_text) {
            texts.push((id, values));
        }
        if let (Some(pages), Some(hashes)) = (pages, images.as_deref().and_then(decode_images)) {
            comics.push((id, pages, hashes));
        }
    }
    let mut links = text_links(&texts);
    links.extend(comic_links(&mut comics));
    Ok(links)
}

fn decode_text(bytes: &[u8]) -> Option<Vec<u32>> {
    (bytes.len() == HASHES * 4).then(|| {
        bytes
            .chunks_exact(4)
            .map(|chunk| u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
            .collect()
    })
}

fn decode_images(bytes: &[u8]) -> Option<[u64; 3]> {
    let mut hashes = [0; 3];
    if bytes.len() != hashes.len() * 8 {
        return None;
    }
    for (hash, chunk) in hashes.iter_mut().zip(bytes.chunks_exact(8)) {
        let mut array = [0; 8];
        array.copy_from_slice(chunk);
        *hash = u64::from_le_bytes(array);
    }
    Some(hashes)
}

/// Text pairs from the LSH buckets, kept when similar enough.
fn text_links(texts: &[(BookId, Vec<u32>)]) -> Vec<(BookId, BookId, f32)> {
    let mut buckets: HashMap<(usize, u64), Vec<usize>> = HashMap::new();
    for (index, (_, values)) in texts.iter().enumerate() {
        for (band, rows) in values.chunks_exact(ROWS).enumerate() {
            let bytes: Vec<u8> = rows.iter().flat_map(|value| value.to_le_bytes()).collect();
            let key = hash64(&bytes);
            buckets.entry((band, key)).or_default().push(index);
        }
    }
    let mut seen = HashSet::new();
    let mut links = Vec::new();
    for members in buckets.values().filter(|members| members.len() > 1) {
        for (position, first) in members.iter().enumerate() {
            for second in &members[position + 1..] {
                if !seen.insert((*first, *second)) {
                    continue;
                }
                let similarity = text_similarity(&texts[*first].1, &texts[*second].1);
                if similarity >= MIN_TEXT_SIMILARITY {
                    links.push((texts[*first].0, texts[*second].0, similarity));
                }
            }
        }
    }
    links.sort_by_key(|(first, second, _)| (*first, *second));
    links
}

/// Estimated Jaccard similarity of two MinHash signatures.
fn text_similarity(first: &[u32], second: &[u32]) -> f32 {
    let equal = first
        .iter()
        .zip(second)
        .filter(|(left, right)| left == right)
        .count();
    ratio(equal, first.len().max(1))
}

/// Comic pairs with close page counts and matching page hashes.
fn comic_links(comics: &mut [(BookId, u32, [u64; 3])]) -> Vec<(BookId, BookId, f32)> {
    comics.sort_by_key(|(id, pages, _)| (*pages, *id));
    let mut links = Vec::new();
    for (index, (first, pages, hashes)) in comics.iter().enumerate() {
        for (second, other_pages, other_hashes) in &comics[index + 1..] {
            if !close_page_counts(*pages, *other_pages) {
                break; // sorted by page count: the next ones are further
            }
            let matches = hashes
                .iter()
                .zip(other_hashes)
                .filter(|(left, right)| hashes_match(**left, **right))
                .count();
            if matches >= MIN_PAGE_MATCHES {
                let (low, high) = ((*first).min(*second), (*first).max(*second));
                links.push((low, high, ratio(matches, hashes.len())));
            }
        }
    }
    links.sort_by_key(|(first, second, _)| (*first, *second));
    links
}

/// Page counts differing by at most 2 pages or 5 %: a credits page or a
/// split spread more or less.
fn close_page_counts(first: u32, second: u32) -> bool {
    first.abs_diff(second) <= (first.max(second) / 20).max(2)
}

/// Two informative (not flat) page hashes differing by few bits.
fn hashes_match(first: u64, second: u64) -> bool {
    first != 0 && second != 0 && (first ^ second).count_ones() <= MAX_DISTANCE
}

#[allow(clippy::cast_precision_loss)] // small counts
fn ratio(part: usize, whole: usize) -> f32 {
    part as f32 / whole as f32
}

/// MinHash of the 8-word shingles of the whole book, chapters joined so the
/// way the text is split into files does not matter.
fn text_signature(epub: &EpubRecord) -> Option<Vec<u32>> {
    let seeds: Vec<u64> = (0..HASHES as u64)
        .map(|index| mix(index ^ 0x5EED))
        .collect();
    let mut minimums = vec![u64::MAX; HASHES];
    let mut window: Vec<u64> = Vec::with_capacity(WINDOW);
    let mut words = 0;
    for chapter in 0..epub.chapters().len() {
        let document = match epub.read_chapter(chapter) {
            Ok(document) => document,
            Err(error) => {
                log::debug!("signature skips chapter {chapter}: {error}");
                continue;
            }
        };
        let blocks = document
            .blocks
            .iter()
            .filter(|block| !matches!(block.kind, BlockKind::Image { .. }));
        for block in blocks {
            for word in normalise(&block.plain_text()).split_whitespace() {
                words += 1;
                if window.len() == WINDOW {
                    window.remove(0);
                }
                window.push(hash64(word.as_bytes()));
                if window.len() == WINDOW {
                    let bytes: Vec<u8> =
                        window.iter().flat_map(|hash| hash.to_le_bytes()).collect();
                    let shingle = hash64(&bytes);
                    for (minimum, seed) in minimums.iter_mut().zip(&seeds) {
                        *minimum = (*minimum).min(mix(shingle ^ seed));
                    }
                }
            }
        }
    }
    (words >= MIN_WORDS).then(|| {
        minimums
            .into_iter()
            .map(|value| u32::try_from(value >> 32).unwrap_or(u32::MAX))
            .collect()
    })
}

/// XXH3 of `bytes`, low 64 bits (the 128-bit variant is the one enabled).
#[allow(clippy::cast_possible_truncation)] // keeping the low half is the point
fn hash64(bytes: &[u8]) -> u64 {
    twox_hash::XxHash3_128::oneshot(bytes) as u64
}

/// SplitMix64 finaliser: a cheap, well-mixed hash of a 64-bit value.
fn mix(value: u64) -> u64 {
    let mut mixed = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^ (mixed >> 31)
}

/// dHash of the cover, middle and last pages, `None` if none decodes.
fn page_hashes(comic: &ComicRecord) -> Option<[u64; 3]> {
    let count = comic.page_count();
    if count == 0 {
        return None;
    }
    let mut hashes = [0; 3];
    for (hash, index) in hashes.iter_mut().zip([0, count / 2, count - 1]) {
        *hash = comic
            .read_page(index)
            .ok()
            .and_then(|page| difference_hash(&page.data))
            .unwrap_or(0);
    }
    hashes.iter().any(|hash| *hash != 0).then_some(hashes)
}

/// 64-bit difference hash: the image shrunk to 9×8 grey pixels, one bit per
/// pair of horizontal neighbours (set when brightness increases). Resizing
/// and re-encoding barely change it; a flat image gives 0.
fn difference_hash(data: &[u8]) -> Option<u64> {
    let small = image::load_from_memory(data)
        .ok()?
        .resize_exact(9, 8, FilterType::Triangle)
        .to_luma8();
    let mut hash = 0_u64;
    for row in 0..8 {
        for column in 0..8 {
            let left = small.get_pixel(column, row).0[0];
            let right = small.get_pixel(column + 1, row).0[0];
            hash = (hash << 1) | u64::from(left < right);
        }
    }
    Some(hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signature(seed: u32) -> Vec<u32> {
        (0..HASHES as u32).map(|index| index * 7 + seed).collect()
    }

    #[test]
    fn test_text_similarity_counts_equal_values() {
        let first = signature(0);
        let mut second = first.clone();
        for value in second.iter_mut().take(HASHES / 4) {
            *value += 1;
        }
        assert!((text_similarity(&first, &first) - 1.0).abs() < f32::EPSILON);
        assert!((text_similarity(&first, &second) - 0.75).abs() < f32::EPSILON);
        assert!(text_similarity(&first, &signature(1)) < MIN_TEXT_SIMILARITY);
    }

    #[test]
    fn test_text_links_need_a_shared_band_and_enough_similarity() {
        let base = signature(0);
        let mut close = base.clone();
        for value in close.iter_mut().skip(HASHES / 2) {
            *value += 1; // half the values: similarity 0.5
        }
        let texts = [
            (BookId(1), base),
            (BookId(2), close),
            (BookId(3), signature(3)),
        ];
        assert_eq!(text_links(&texts), [(BookId(1), BookId(2), 0.5)]);
    }

    #[test]
    fn test_comic_links_filter_by_pages_then_hashes() {
        let hashes = [
            0xF0F0_F0F0_0F0F_0F0F,
            0x1234_5678_9ABC_DEF0,
            0xFFFF_0000_FFFF_0000,
        ];
        let mut shifted = hashes;
        shifted[2] = 0x0000_FFFF_0000_FFFF; // last page differs
        shifted[0] ^= 0b111; // re-encoded cover: 3 bits off
        let mut comics = [
            (BookId(4), 200, shifted),
            (BookId(1), 201, hashes),
            (BookId(2), 260, hashes), // too many pages more
            (BookId(3), 200, [0, 0, hashes[2]]),
        ];
        assert_eq!(
            comic_links(&mut comics),
            [(BookId(1), BookId(4), 2.0 / 3.0)]
        );
    }

    #[test]
    fn test_close_page_counts_allow_a_few_pages() {
        assert!(close_page_counts(10, 12));
        assert!(!close_page_counts(10, 13));
        assert!(close_page_counts(200, 210));
        assert!(!close_page_counts(200, 211));
    }

    #[test]
    fn test_flat_hashes_never_match() {
        assert!(!hashes_match(0, 0));
        assert!(hashes_match(0b1010, 0b1011));
        assert!(!hashes_match(u64::MAX, 0xFFFF));
    }

    #[test]
    fn test_blobs_round_trip_and_reject_bad_lengths() {
        let values = signature(5);
        let bytes: Vec<u8> = values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        assert_eq!(decode_text(&bytes), Some(values));
        assert_eq!(decode_text(&bytes[1..]), None);
        let hashes = [1, u64::MAX, 3];
        let bytes: Vec<u8> = hashes.iter().flat_map(|hash| hash.to_le_bytes()).collect();
        assert_eq!(decode_images(&bytes), Some(hashes));
        assert_eq!(decode_images(&[0; 3]), None);
    }

    #[test]
    fn test_difference_hash_of_flat_and_garbage_images() {
        let mut png = Vec::new();
        image::DynamicImage::new_luma8(30, 20)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        assert_eq!(difference_hash(&png), Some(0));
        assert_eq!(difference_hash(b"garbage"), None);
    }

    #[test]
    fn test_difference_hash_survives_resizing() {
        let picture = |width: u32, height: u32| {
            let image = image::GrayImage::from_fn(width, height, |column, row| {
                let cell = (column * 9 / width) * 31 + (row * 8 / height) * 17;
                image::Luma([u8::try_from(cell * 47 % 251).unwrap()])
            });
            let mut png = Vec::new();
            image::DynamicImage::ImageLuma8(image)
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .unwrap();
            png
        };
        let large = difference_hash(&picture(900, 1200)).unwrap();
        let small = difference_hash(&picture(300, 400)).unwrap();
        assert_ne!(large, 0);
        assert!(hashes_match(large, small), "{large:064b} vs {small:064b}");
    }

    #[test]
    fn test_mix_spreads_close_values() {
        assert_ne!(mix(1), mix(2));
        assert!((mix(1) ^ mix(2)).count_ones() > 16);
    }
}
