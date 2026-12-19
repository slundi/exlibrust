//! Natural ("human") string ordering: `page2` sorts before `page10`.

use std::{cmp::Ordering, iter::Peekable, str::Chars};

/// Compares two strings, treating runs of ASCII digits as numbers and
/// ignoring ASCII case for everything else.
///
/// Ties (e.g. `a01` vs `a1`, `A` vs `a`) are broken with plain byte order so
/// the result is a total order, suitable for `sort_by`.
///
/// # Examples
///
/// ```
/// use exlibrust_core::natural_cmp;
///
/// let mut pages = vec!["page10.jpg", "Page2.jpg", "page1.jpg"];
/// pages.sort_by(|left, right| natural_cmp(left, right));
/// assert_eq!(pages, ["page1.jpg", "Page2.jpg", "page10.jpg"]);
/// ```
#[must_use]
pub fn natural_cmp(left: &str, right: &str) -> Ordering {
    let mut left_chars = left.chars().peekable();
    let mut right_chars = right.chars().peekable();
    loop {
        let ordering = match (left_chars.peek().copied(), right_chars.peek().copied()) {
            (None, None) => return left.cmp(right),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(left_char), Some(right_char))
                if left_char.is_ascii_digit() && right_char.is_ascii_digit() =>
            {
                compare_numbers(
                    &take_digits(&mut left_chars),
                    &take_digits(&mut right_chars),
                )
            }
            (Some(left_char), Some(right_char)) => {
                left_chars.next();
                right_chars.next();
                left_char
                    .to_ascii_lowercase()
                    .cmp(&right_char.to_ascii_lowercase())
            }
        };
        if ordering != Ordering::Equal {
            return ordering;
        }
    }
}

fn take_digits(chars: &mut Peekable<Chars<'_>>) -> String {
    let mut digits = String::new();
    while let Some(digit) = chars.next_if(char::is_ascii_digit) {
        digits.push(digit);
    }
    digits
}

/// Compares two digit strings by numeric value, without overflow.
fn compare_numbers(left: &str, right: &str) -> Ordering {
    let left = left.trim_start_matches('0');
    let right = right.trim_start_matches('0');
    left.len().cmp(&right.len()).then_with(|| left.cmp(right))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(mut names: Vec<&str>) -> Vec<&str> {
        names.sort_by(|left, right| natural_cmp(left, right));
        names
    }

    #[test]
    fn test_natural_cmp_orders_numbers_by_value() {
        assert_eq!(
            sorted(vec!["p10.png", "p9.png", "p100.png", "p1.png"]),
            ["p1.png", "p9.png", "p10.png", "p100.png"]
        );
    }

    #[test]
    fn test_natural_cmp_handles_leading_zeros_and_huge_numbers() {
        assert_eq!(natural_cmp("001", "2"), Ordering::Less);
        assert_eq!(
            natural_cmp("99999999999999999999999", "100000000000000000000000"),
            Ordering::Less
        );
        // Same value: tie broken by byte order, never Equal for different strings.
        assert_ne!(natural_cmp("a01", "a1"), Ordering::Equal);
    }

    #[test]
    fn test_natural_cmp_ignores_ascii_case() {
        assert_eq!(sorted(vec!["b", "A", "C"]), ["A", "b", "C"]);
        assert_eq!(natural_cmp("abc", "abc"), Ordering::Equal);
    }

    #[test]
    fn test_natural_cmp_prefix_sorts_first() {
        assert_eq!(natural_cmp("page", "page1"), Ordering::Less);
        assert_eq!(natural_cmp("page1", "page"), Ordering::Greater);
    }

    #[test]
    fn test_natural_cmp_sorts_nested_chapters() {
        assert_eq!(
            sorted(vec!["ch10/001.jpg", "ch2/010.jpg", "ch2/002.jpg"]),
            ["ch2/002.jpg", "ch2/010.jpg", "ch10/001.jpg"]
        );
    }

    #[test]
    fn test_natural_cmp_digit_versus_letter() {
        assert_eq!(natural_cmp("1a", "a1"), Ordering::Less);
    }
}
