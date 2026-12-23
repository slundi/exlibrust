//! Double-page spreads of comics: which pages are shown together, page
//! turns over pairs, landscape scans shown alone, reading direction.
//!
//! Front-ends keep the fit, zoom and pan (a terminal composes the picture
//! itself, a webview scales with CSS); the pairing rules live here so every
//! reader turns pages the same way.

use crate::{MediaKind, ReadingDirection};

/// How the pages of a comic are put on screen: one by one, or by pairs
/// after the cover (1-2, 3-4, …).
///
/// # Examples
///
/// ```
/// use exlibrust_core::Spreads;
///
/// let spreads = Spreads { page_count: 6, double: true };
/// assert_eq!(spreads.pages(0), [0]); // the cover is alone
/// assert_eq!(spreads.pages(1), [1, 2]);
/// assert_eq!(spreads.next(1, 2), Some(3));
/// assert_eq!(spreads.previous(3), Some(1));
/// assert_eq!(spreads.align(4), 3);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Spreads {
    /// Pages in the comic.
    pub page_count: usize,
    /// Pages go by pairs; otherwise one at a time.
    pub double: bool,
}

impl Spreads {
    /// Pages to show from `first`: two in double mode, unless `first` is
    /// the cover or the last page. Whether both are shown also depends on
    /// their shape ([`shown_count`]).
    #[must_use]
    pub fn pages(self, first: usize) -> Vec<usize> {
        if self.double && first > 0 && first + 1 < self.page_count {
            vec![first, first + 1]
        } else {
            vec![first]
        }
    }

    /// First page to show for `page`: the start of its pair in double mode
    /// ([`spread_start`]), `page` itself otherwise.
    #[must_use]
    pub fn align(self, page: usize) -> usize {
        if self.double {
            spread_start(page)
        } else {
            page
        }
    }

    /// First page after what is shown (`first` to `last_shown`), or `None`
    /// at the end. Not re-aligned: after a landscape page shown alone, pairs
    /// start anew.
    #[must_use]
    pub fn next(self, first: usize, last_shown: usize) -> Option<usize> {
        let next = last_shown.max(first) + 1;
        (next < self.page_count).then_some(next)
    }

    /// First page before `first`, or `None` on the cover: two pages back in
    /// double mode (never before page 1, the cover stays alone).
    #[must_use]
    pub fn previous(self, first: usize) -> Option<usize> {
        match first {
            0 => None,
            _ if self.double && first > 1 => Some(first.saturating_sub(2).max(1)),
            _ => Some(first - 1),
        }
    }
}

/// First page of the spread holding `page`: the cover is alone, then pages
/// go by pairs (1-2, 3-4, …).
///
/// # Examples
///
/// ```
/// use exlibrust_core::spread_start;
///
/// assert_eq!(spread_start(0), 0);
/// assert_eq!(spread_start(2), 1);
/// assert_eq!(spread_start(3), 3);
/// ```
#[must_use]
pub fn spread_start(page: usize) -> usize {
    if page == 0 { 0 } else { page - (page - 1) % 2 }
}

/// How many of the requested pages (their `(width, height)` in pixels, in
/// reading order) are shown: a landscape page is already a double spread in
/// the scan, so a pair holding one shows only the first page.
///
/// # Examples
///
/// ```
/// use exlibrust_core::shown_count;
///
/// assert_eq!(shown_count(&[(800, 1200), (800, 1200)]), 2);
/// assert_eq!(shown_count(&[(800, 1200), (1600, 1200)]), 1);
/// ```
#[must_use]
pub fn shown_count(sizes: &[(u32, u32)]) -> usize {
    let landscape = |(width, height): &(u32, u32)| width > height;
    if sizes.len() > 1 && sizes.iter().any(landscape) {
        1
    } else {
        sizes.len()
    }
}

/// Whether a comic reads right to left: a manga, or a `ComicInfo.xml` that
/// says so. Pages of a spread are then laid out from right to left, and the
/// page on the left comes next.
///
/// # Examples
///
/// ```
/// use exlibrust_core::{MediaKind, ReadingDirection, is_right_to_left};
///
/// assert!(is_right_to_left(MediaKind::Manga, ReadingDirection::LeftToRight));
/// assert!(!is_right_to_left(MediaKind::Comic, ReadingDirection::LeftToRight));
/// ```
#[must_use]
pub fn is_right_to_left(kind: MediaKind, direction: ReadingDirection) -> bool {
    kind == MediaKind::Manga || direction == ReadingDirection::RightToLeft
}

#[cfg(test)]
mod tests {
    use super::*;

    const SINGLE: Spreads = Spreads {
        page_count: 5,
        double: false,
    };
    const DOUBLE: Spreads = Spreads {
        page_count: 5,
        double: true,
    };

    #[test]
    fn test_pages_pairs_after_the_cover_only_in_double_mode() {
        assert_eq!(SINGLE.pages(1), [1]);
        assert_eq!(DOUBLE.pages(0), [0]);
        assert_eq!(DOUBLE.pages(1), [1, 2]);
        assert_eq!(DOUBLE.pages(3), [3, 4]);
        assert_eq!(DOUBLE.pages(4), [4], "the last page has no partner");
    }

    #[test]
    fn test_align_goes_to_the_start_of_the_pair() {
        assert_eq!(SINGLE.align(2), 2);
        assert_eq!(DOUBLE.align(0), 0);
        assert_eq!(DOUBLE.align(2), 1);
        assert_eq!(DOUBLE.align(4), 3);
    }

    #[test]
    fn test_next_follows_the_last_shown_page() {
        assert_eq!(SINGLE.next(0, 0), Some(1));
        assert_eq!(DOUBLE.next(1, 2), Some(3));
        // A landscape page shown alone: the next pair starts after it.
        assert_eq!(DOUBLE.next(1, 1), Some(2));
        assert_eq!(DOUBLE.next(3, 4), None);
        assert_eq!(SINGLE.next(4, 4), None);
    }

    #[test]
    fn test_previous_keeps_the_cover_alone() {
        assert_eq!(SINGLE.previous(0), None);
        assert_eq!(DOUBLE.previous(0), None);
        assert_eq!(SINGLE.previous(3), Some(2));
        assert_eq!(DOUBLE.previous(3), Some(1));
        assert_eq!(DOUBLE.previous(2), Some(1));
        assert_eq!(DOUBLE.previous(1), Some(0));
    }

    #[test]
    fn test_spread_start_pairs_from_page_one() {
        assert_eq!(spread_start(0), 0);
        assert_eq!(spread_start(1), 1);
        assert_eq!(spread_start(2), 1);
        assert_eq!(spread_start(3), 3);
        assert_eq!(spread_start(4), 3);
    }

    #[test]
    fn test_shown_count_shows_landscape_pages_alone() {
        assert_eq!(shown_count(&[]), 0);
        assert_eq!(shown_count(&[(2000, 1000)]), 1);
        assert_eq!(shown_count(&[(1000, 2000), (1000, 2000)]), 2);
        assert_eq!(shown_count(&[(2000, 1000), (1000, 2000)]), 1);
        assert_eq!(shown_count(&[(1000, 1000), (1000, 1000)]), 2);
    }

    #[test]
    fn test_is_right_to_left_from_kind_or_direction() {
        assert!(is_right_to_left(
            MediaKind::Manga,
            ReadingDirection::LeftToRight
        ));
        assert!(is_right_to_left(
            MediaKind::Comic,
            ReadingDirection::RightToLeft
        ));
        assert!(!is_right_to_left(
            MediaKind::Book,
            ReadingDirection::LeftToRight
        ));
    }
}
