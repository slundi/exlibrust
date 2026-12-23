//! ISBN-10 / ISBN-13 parsing, validation and conversion.

use std::{fmt, str::FromStr};

use crate::{Error, Result};

/// Prefixes stripped (case-insensitively) before parsing, longest first so
/// `isbn-13` is not mistaken for `isbn` followed by garbage.
const PREFIXES: [&str; 6] = [
    "urn:isbn:",
    "isbn-13",
    "isbn-10",
    "isbn13",
    "isbn10",
    "isbn",
];

/// A validated ISBN, stored in canonical 13-digit form.
///
/// ISBN-10 input is converted to ISBN-13 (`978` prefix) so two editions'
/// identifiers compare equal regardless of how they were written.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Isbn(String);

impl Isbn {
    /// Parses an ISBN-10 or ISBN-13.
    ///
    /// Accepts hyphens and spaces as separators and the prefixes found in OPF
    /// `dc:identifier` values and on copyright pages (`urn:isbn:`, `ISBN`,
    /// `ISBN-13:`…). The check digit is verified.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::Isbn;
    ///
    /// let isbn = Isbn::parse("urn:isbn:0-306-40615-2").unwrap();
    /// assert_eq!(isbn.as_isbn13(), "9780306406157");
    /// assert_eq!(isbn.to_isbn10().as_deref(), Some("0306406152"));
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidIsbn`] when the length, characters, check digit
    /// or ISBN-13 prefix (`978`/`979`) are wrong.
    pub fn parse(input: &str) -> Result<Self> {
        let invalid = || Error::InvalidIsbn(input.to_owned());
        let digits: Vec<u8> = strip_prefix(input)
            .chars()
            .filter(|character| !matches!(character, '-' | ' '))
            .enumerate()
            .map(|(position, character)| match character {
                '0'..='9' => Some(character as u8 - b'0'),
                // `X` (= 10) is only valid as the ISBN-10 check digit.
                'X' | 'x' if position == 9 => Some(10),
                _ => None,
            })
            .collect::<Option<_>>()
            .ok_or_else(invalid)?;

        match digits.len() {
            10 if isbn10_checksum(&digits).is_multiple_of(11) => {
                let mut isbn13 = vec![9, 7, 8];
                isbn13.extend_from_slice(&digits[..9]);
                isbn13.push(isbn13_check_digit(&isbn13));
                Ok(Self(to_string(&isbn13)))
            }
            13 if digits.starts_with(&[9, 7])
                && matches!(digits[2], 8 | 9)
                && isbn13_check_digit(&digits[..12]) == digits[12] =>
            {
                Ok(Self(to_string(&digits)))
            }
            _ => Err(invalid()),
        }
    }

    /// The 13 digits, without separators.
    #[must_use]
    pub fn as_isbn13(&self) -> &str {
        &self.0
    }

    /// The ISBN-10 form, only defined for `978`-prefixed ISBNs.
    #[must_use]
    pub fn to_isbn10(&self) -> Option<String> {
        let body = self.0.strip_prefix("978")?;
        let mut digits: Vec<u8> = body.bytes().take(9).map(|byte| byte - b'0').collect();
        digits.push(0);
        let check = (11 - isbn10_checksum(&digits) % 11) % 11;
        let mut isbn10 = to_string(&digits[..9]);
        isbn10.push(if check == 10 {
            'X'
        } else {
            char::from(b'0' + check as u8)
        });
        Some(isbn10)
    }
}

impl FromStr for Isbn {
    type Err = Error;

    fn from_str(input: &str) -> Result<Self> {
        Self::parse(input)
    }
}

impl fmt::Display for Isbn {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Written as the 13 digits ([`Isbn::as_isbn13`]).
#[cfg(feature = "serde")]
impl serde::Serialize for Isbn {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// Read with [`Isbn::parse`]: ISBN-10 or ISBN-13, check digit verified.
#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Isbn {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

fn strip_prefix(input: &str) -> &str {
    let trimmed = input.trim();
    // ASCII lowercasing keeps byte offsets identical, so slicing `trimmed`
    // at the prefix length is always on a char boundary.
    let lowered = trimmed.to_ascii_lowercase();
    PREFIXES
        .iter()
        .find(|prefix| lowered.starts_with(*prefix))
        .map_or(trimmed, |prefix| &trimmed[prefix.len()..])
        .trim_start_matches([':', ' '])
}

/// Weighted sum 10..1 over the 10 digits; a valid ISBN-10 is divisible by 11.
fn isbn10_checksum(digits: &[u8]) -> u32 {
    digits
        .iter()
        .zip((1..=10).rev())
        .map(|(digit, weight)| u32::from(*digit) * weight)
        .sum()
}

/// Check digit for the first 12 digits of an ISBN-13 (weights 1, 3, 1, 3…).
fn isbn13_check_digit(first_twelve: &[u8]) -> u8 {
    let sum: u32 = first_twelve
        .iter()
        .zip([1, 3].into_iter().cycle())
        .map(|(digit, weight)| u32::from(*digit) * weight)
        .sum();
    // `sum % 10` < 10, so the result always fits in a u8.
    ((10 - sum % 10) % 10) as u8
}

fn to_string(digits: &[u8]) -> String {
    digits
        .iter()
        .map(|digit| char::from(b'0' + digit))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_isbn10_converts_to_isbn13() {
        let isbn = Isbn::parse("0-306-40615-2").unwrap();
        assert_eq!(isbn.as_isbn13(), "9780306406157");
    }

    #[test]
    fn test_parse_isbn10_with_x_check_digit() {
        let isbn = Isbn::parse("080442957x").unwrap();
        assert_eq!(isbn.as_isbn13(), "9780804429573");
        assert_eq!(isbn.to_isbn10().as_deref(), Some("080442957X"));
    }

    #[test]
    fn test_parse_isbn13_with_separators_and_prefixes() {
        for input in [
            "978-0-306-40615-7",
            "978 0 306 40615 7",
            "ISBN 978-0-306-40615-7",
            "ISBN-13: 9780306406157",
            "urn:isbn:9780306406157",
            "  isbn:9780306406157  ",
        ] {
            assert_eq!(
                Isbn::parse(input).unwrap().as_isbn13(),
                "9780306406157",
                "{input}"
            );
        }
    }

    #[test]
    fn test_parse_979_prefix_has_no_isbn10() {
        let isbn: Isbn = "979-10-90636-07-1".parse().unwrap();
        assert_eq!(isbn.to_string(), "9791090636071");
        assert_eq!(isbn.to_isbn10(), None);
    }

    #[test]
    fn test_parse_isbn10_and_isbn13_forms_are_equal() {
        assert_eq!(
            Isbn::parse("0306406152").unwrap(),
            Isbn::parse("9780306406157").unwrap()
        );
    }

    #[test]
    fn test_parse_wrong_check_digit_returns_error() {
        assert!(matches!(
            Isbn::parse("0-306-40615-3"),
            Err(Error::InvalidIsbn(_))
        ));
        assert!(matches!(
            Isbn::parse("9780306406158"),
            Err(Error::InvalidIsbn(_))
        ));
    }

    #[test]
    fn test_parse_rejects_bad_shape() {
        for input in [
            "",
            "123",
            "97803064061570", // 14 digits
            "X306406152",     // X not in check position
            "9770306406158",  // valid EAN-13, but not a Bookland 978/979 prefix
            "978-0-306-4061A-7",
            "ISBN",
        ] {
            assert!(Isbn::parse(input).is_err(), "{input:?} should be rejected");
        }
    }

    #[test]
    fn test_parse_keeps_original_input_in_error() {
        let error = Isbn::parse("not an isbn").unwrap_err();
        assert_eq!(error.to_string(), "invalid ISBN: \"not an isbn\"");
    }

    #[test]
    fn test_to_isbn10_check_digit_zero() {
        // Sum of weighted digits is already a multiple of 11 → check digit 0.
        let isbn = Isbn::parse("9781234567835").unwrap();
        assert_eq!(isbn.to_isbn10().as_deref(), Some("1234567830"));
    }
}
