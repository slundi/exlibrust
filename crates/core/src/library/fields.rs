//! [`FieldSet`]: a set of metadata fields, used to lock fields against
//! automatic overwrites.

use std::ops::{BitOr, BitOrAssign};

use crate::BookMetadata;

/// A set of [`BookMetadata`] fields.
///
/// Locked fields are kept as the user set them: automatic sources
/// ([`Library::merge_metadata`](super::Library::merge_metadata)) skip them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct FieldSet(u16);

impl FieldSet {
    /// No field.
    pub const EMPTY: Self = Self(0);
    /// `title`.
    pub const TITLE: Self = Self(1);
    /// `authors`.
    pub const AUTHORS: Self = Self(1 << 1);
    /// `synopsis`.
    pub const SYNOPSIS: Self = Self(1 << 2);
    /// `isbn`.
    pub const ISBN: Self = Self(1 << 3);
    /// `language`.
    pub const LANGUAGE: Self = Self(1 << 4);
    /// `publisher`.
    pub const PUBLISHER: Self = Self(1 << 5);
    /// `series` and `series_index`.
    pub const SERIES: Self = Self(1 << 6);
    /// `tags`.
    pub const TAGS: Self = Self(1 << 7);
    /// `year`.
    pub const YEAR: Self = Self(1 << 8);
    /// Every field.
    pub const ALL: Self = Self((1 << 9) - 1);

    /// `true` if every field of `other` is in `self`.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// `true` if the set is empty.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Fields of `self` not in `other`.
    #[must_use]
    pub const fn difference(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Fields in both `self` and `other`.
    #[must_use]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// Raw bits, as stored in the database.
    #[must_use]
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// Builds a set from raw bits, ignoring unknown ones.
    #[must_use]
    pub const fn from_bits(bits: u16) -> Self {
        Self(bits & Self::ALL.0)
    }

    /// Fields whose value differs between `old` and `new`, e.g. to lock what
    /// the user just edited in a form.
    #[must_use]
    pub fn changed(old: &BookMetadata, new: &BookMetadata) -> Self {
        let mut changed = Self::EMPTY;
        let mut mark = |differs: bool, field: Self| {
            if differs {
                changed |= field;
            }
        };
        mark(old.title != new.title, Self::TITLE);
        mark(old.authors != new.authors, Self::AUTHORS);
        mark(old.synopsis != new.synopsis, Self::SYNOPSIS);
        mark(old.isbn != new.isbn, Self::ISBN);
        mark(old.language != new.language, Self::LANGUAGE);
        mark(old.publisher != new.publisher, Self::PUBLISHER);
        mark(
            old.series != new.series || old.series_index != new.series_index,
            Self::SERIES,
        );
        mark(old.tags != new.tags, Self::TAGS);
        mark(old.year != new.year, Self::YEAR);
        changed
    }
}

impl FieldSet {
    /// Every field with its name, the [`BookMetadata`] field it stands for
    /// (`series` covers `series_index` too), in display order.
    pub const NAMED: [(Self, &'static str); 9] = [
        (Self::TITLE, "title"),
        (Self::AUTHORS, "authors"),
        (Self::SERIES, "series"),
        (Self::LANGUAGE, "language"),
        (Self::PUBLISHER, "publisher"),
        (Self::YEAR, "year"),
        (Self::ISBN, "isbn"),
        (Self::TAGS, "tags"),
        (Self::SYNOPSIS, "synopsis"),
    ];

    /// Names of the fields in the set, in [`FieldSet::NAMED`] order.
    ///
    /// # Examples
    ///
    /// ```
    /// use exlibrust_core::FieldSet;
    ///
    /// let set = FieldSet::TAGS | FieldSet::TITLE;
    /// assert_eq!(set.names().collect::<Vec<_>>(), ["title", "tags"]);
    /// ```
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        Self::NAMED
            .into_iter()
            .filter(move |(field, _)| self.contains(*field))
            .map(|(_, name)| name)
    }

    /// The field named `name` ([`FieldSet::NAMED`]), if any.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::NAMED
            .into_iter()
            .find(|(_, known)| *known == name)
            .map(|(field, _)| field)
    }
}

/// Written as the list of [field names](FieldSet::names).
#[cfg(feature = "serde")]
impl serde::Serialize for FieldSet {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.names())
    }
}

/// Read from a list of [field names](FieldSet::names); an unknown name is
/// an error.
#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for FieldSet {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let names = Vec::<String>::deserialize(deserializer)?;
        names.iter().try_fold(Self::EMPTY, |set, name| {
            Self::from_name(name)
                .map(|field| set | field)
                .ok_or_else(|| serde::de::Error::unknown_variant(name, &FIELD_NAMES))
        })
    }
}

/// Names of [`FieldSet::NAMED`], for error messages.
#[cfg(feature = "serde")]
const FIELD_NAMES: [&str; 9] = [
    "title",
    "authors",
    "series",
    "language",
    "publisher",
    "year",
    "isbn",
    "tags",
    "synopsis",
];

impl BitOr for FieldSet {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOrAssign for FieldSet {
    fn bitor_assign(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_names_cover_every_field_once() {
        let all: Vec<&str> = FieldSet::ALL.names().collect();
        assert_eq!(all.len(), 9);
        let mut union = FieldSet::EMPTY;
        for name in all {
            let field = FieldSet::from_name(name).unwrap();
            assert!(!union.contains(field), "{name} named twice");
            union |= field;
        }
        assert_eq!(union, FieldSet::ALL);
        assert_eq!(FieldSet::EMPTY.names().count(), 0);
    }

    #[test]
    fn test_from_name_rejects_unknown_names() {
        assert_eq!(FieldSet::from_name("isbn"), Some(FieldSet::ISBN));
        assert_eq!(FieldSet::from_name("ISBN"), None);
        assert_eq!(FieldSet::from_name("series_index"), None);
    }

    #[test]
    fn test_set_operations() {
        let set = FieldSet::TITLE | FieldSet::TAGS;
        assert!(set.contains(FieldSet::TITLE));
        assert!(!set.contains(FieldSet::AUTHORS));
        assert!(FieldSet::ALL.contains(set));
        assert_eq!(set.difference(FieldSet::TITLE), FieldSet::TAGS);
        assert!(FieldSet::EMPTY.is_empty());
        assert!(!set.is_empty());
    }

    #[test]
    fn test_bits_round_trip_and_ignore_unknown() {
        let set = FieldSet::ISBN | FieldSet::SERIES;
        assert_eq!(FieldSet::from_bits(set.bits()), set);
        assert_eq!(FieldSet::from_bits(u16::MAX), FieldSet::ALL);
    }

    #[test]
    fn test_changed_lists_differing_fields() {
        let old = BookMetadata {
            title: Some("A".into()),
            ..Default::default()
        };
        let new = BookMetadata {
            title: Some("B".into()),
            series_index: Some(2.0),
            tags: vec!["x".into()],
            ..Default::default()
        };
        assert_eq!(
            FieldSet::changed(&old, &new),
            FieldSet::TITLE | FieldSet::SERIES | FieldSet::TAGS
        );
        assert_eq!(FieldSet::changed(&old, &old), FieldSet::EMPTY);
    }

    #[test]
    fn test_intersection_keeps_common_fields() {
        let set = FieldSet::TITLE | FieldSet::TAGS;
        assert_eq!(
            set.intersection(FieldSet::TAGS | FieldSet::YEAR),
            FieldSet::TAGS
        );
        assert!(set.intersection(FieldSet::ISBN).is_empty());
    }

    #[test]
    fn test_changed_includes_year_and_all_contains_it() {
        let old = BookMetadata::default();
        let new = BookMetadata {
            year: Some(1965),
            ..Default::default()
        };
        assert_eq!(FieldSet::changed(&old, &new), FieldSet::YEAR);
        assert!(FieldSet::ALL.contains(FieldSet::YEAR));
        assert_eq!(FieldSet::from_bits(FieldSet::YEAR.bits()), FieldSet::YEAR);
    }
}
