//! Title and author normalisation, and the similarity measures used to
//! score candidates.

use crate::library::text::normalise;

/// Leading articles dropped from titles (English, French, German, Spanish,
/// Italian), already normalised (`L'Œuvre` → `l oeuvre`).
const ARTICLES: &[&str] = &[
    "the", "a", "an", "le", "la", "les", "l", "un", "une", "des", "der", "die", "das", "ein",
    "eine", "el", "los", "las", "una", "il", "lo", "gli", "uno",
];
/// Least similarity for two name words to count as the same
/// (`kentarou` / `kentaro`).
const SAME_WORD: f32 = 0.8;

/// A title reduced for comparison: lowercase, Latin diacritics folded,
/// punctuation dropped, leading article removed.
///
/// # Examples
///
/// ```
/// use exlibrust_core::matching::normalise_title;
///
/// assert_eq!(normalise_title("The Lord of the Rings"), "lord of the rings");
/// assert_eq!(normalise_title("L'Étranger"), "etranger");
/// assert_eq!(normalise_title("Les Misérables!"), "miserables");
/// ```
#[must_use]
pub fn normalise_title(title: &str) -> String {
    let normalised = normalise(title);
    match normalised.split_once(' ') {
        Some((first, rest)) if ARTICLES.contains(&first) => rest.to_owned(),
        _ => normalised,
    }
}

/// An author name reduced for comparison: `Last, First` turned around, then
/// normalised like a title (without the article rule).
///
/// # Examples
///
/// ```
/// use exlibrust_core::matching::normalise_author;
///
/// assert_eq!(normalise_author("Herbert, Frank"), "frank herbert");
/// assert_eq!(normalise_author("Tolkien, J.R.R."), "j r r tolkien");
/// assert_eq!(normalise_author("Émile Zola"), "emile zola");
/// ```
#[must_use]
pub fn normalise_author(name: &str) -> String {
    match name.split_once(',') {
        Some((last, first)) if !first.contains(',') && !last.trim().is_empty() => {
            normalise(&format!("{first} {last}"))
        }
        _ => normalise(name),
    }
}

/// The title before its subtitle: `Dune: Deluxe Edition` → `Dune`.
pub(super) fn main_title(title: &str) -> &str {
    [":", " - ", " – ", " — ", " ("]
        .iter()
        .filter_map(|separator| title.find(separator))
        .min()
        .map_or(title, |end| &title[..end])
}

/// Similarity of two normalised texts from 0 to 1: the Sørensen–Dice
/// coefficient of their character pairs, 1 when equal.
pub(super) fn similarity(left: &str, right: &str) -> f32 {
    if left == right {
        return 1.0;
    }
    let pairs = |text: &str| -> Vec<(char, char)> {
        let characters: Vec<char> = text.chars().collect();
        characters
            .windows(2)
            .map(|pair| (pair[0], pair[1]))
            .collect()
    };
    let left = pairs(left);
    let mut right = pairs(right);
    let total = left.len() + right.len();
    if total == 0 {
        return 0.0;
    }
    let mut common = 0;
    for pair in &left {
        if let Some(index) = right.iter().position(|other| other == pair) {
            right.swap_remove(index);
            common += 1;
        }
    }
    (2 * common) as f32 / total as f32
}

/// Similarity of two author names from 0 to 1: the share of their words
/// that match, in any order (`Miura Kentarou` = `Kentaro Miura`), an
/// initial matching a whole word (`J R R Tolkien` = `John Ronald Reuel
/// Tolkien`).
pub(super) fn author_similarity(left: &str, right: &str) -> f32 {
    let left = normalise_author(left);
    let right = normalise_author(right);
    let left: Vec<&str> = left.split_whitespace().collect();
    let mut right: Vec<&str> = right.split_whitespace().collect();
    let longest = left.len().max(right.len());
    if longest == 0 {
        return 0.0;
    }
    let mut matched = 0;
    for word in &left {
        if let Some(index) = right.iter().position(|other| same_word(word, other)) {
            right.swap_remove(index);
            matched += 1;
        }
    }
    matched as f32 / longest as f32
}

/// Best similarity between any author of `left` and any of `right`, `None`
/// when either list is empty.
pub(super) fn authors_similarity(left: &[String], right: &[String]) -> Option<f32> {
    left.iter()
        .flat_map(|one| right.iter().map(move |other| author_similarity(one, other)))
        .reduce(f32::max)
}

/// Two name words match: equal, an initial and a word starting with it, or
/// close spellings of longer words.
fn same_word(left: &str, right: &str) -> bool {
    let initial = |short: &str, long: &str| short.chars().count() == 1 && long.starts_with(short);
    left == right
        || initial(left, right)
        || initial(right, left)
        || (left.chars().count() >= 4
            && right.chars().count() >= 4
            && similarity(left, right) >= SAME_WORD)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalise_title_drops_leading_articles_only() {
        for (title, normalised) in [
            ("The Hobbit", "hobbit"),
            ("A Game of Thrones", "game of thrones"),
            ("L'Œuvre", "oeuvre"),
            ("Der Process", "process"),
            ("El Aleph", "aleph"),
            ("Gli Indifferenti", "indifferenti"),
            ("Dune", "dune"),
            ("The", "the"),
            ("Theme Park", "theme park"),
            ("  ", ""),
        ] {
            assert_eq!(normalise_title(title), normalised, "{title}");
        }
    }

    #[test]
    fn test_normalise_author_turns_last_first_around() {
        assert_eq!(normalise_author("Miura, Kentarou"), "kentarou miura");
        assert_eq!(normalise_author("Kentarou Miura"), "kentarou miura");
        assert_eq!(normalise_author("A, B, C"), "a b c");
        assert_eq!(normalise_author(", Prince"), "prince");
    }

    #[test]
    fn test_main_title_cuts_the_subtitle() {
        assert_eq!(main_title("Dune: Deluxe Edition"), "Dune");
        assert_eq!(main_title("Berserk - The Black Swordsman"), "Berserk");
        assert_eq!(main_title("Dune (Mass Market)"), "Dune");
        assert_eq!(main_title("Spider-Man"), "Spider-Man");
    }

    #[test]
    fn test_similarity_of_close_and_distant_texts() {
        assert_eq!(similarity("dune", "dune"), 1.0);
        assert!(similarity("berserk", "berzerk") > 0.6);
        assert!(similarity("dune", "dune messiah") < 0.6);
        assert!(similarity("dune", "foundation") < 0.2);
        assert_eq!(similarity("a", "b"), 0.0);
        assert_eq!(similarity("", "x"), 0.0);
    }

    #[test]
    fn test_author_similarity_ignores_order_and_initials() {
        assert_eq!(author_similarity("Miura Kentarou", "Kentaro Miura"), 1.0);
        assert_eq!(author_similarity("Herbert, Frank", "Frank Herbert"), 1.0);
        assert_eq!(
            author_similarity("J.R.R. Tolkien", "John Ronald Reuel Tolkien"),
            1.0
        );
        assert_eq!(author_similarity("Frank Herbert", "Brian Herbert"), 0.5);
        assert_eq!(author_similarity("Frank Herbert", "Isaac Asimov"), 0.0);
        assert_eq!(author_similarity("", "Isaac Asimov"), 0.0);
    }

    #[test]
    fn test_authors_similarity_takes_the_best_pair() {
        let left = ["Kentaro Miura".to_owned()];
        let right = ["Studio Gaga".to_owned(), "Miura, Kentarou".to_owned()];
        assert_eq!(authors_similarity(&left, &right), Some(1.0));
        assert_eq!(authors_similarity(&left, &[]), None);
    }
}
