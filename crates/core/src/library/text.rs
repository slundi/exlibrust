//! Text helpers: FTS5 query escaping and normalisation for duplicate
//! detection.

/// Turns free user input into a safe FTS5 query: every word becomes a quoted
/// prefix term (`"dun"*`), all of them required. FTS5 operators typed by the
/// user (`AND`, `NEAR`, `-`, `:`) are treated as plain text.
///
/// Returns `None` when the input has no words.
pub(crate) fn fts_query(input: &str) -> Option<String> {
    let terms: Vec<String> = input
        .split_whitespace()
        .map(|word| format!("\"{}\"*", word.replace('"', "\"\"")))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

/// Key used to spot the same book twice: normalised title + first author,
/// `None` without a title.
pub(crate) fn match_key(title: Option<&str>, first_author: Option<&str>) -> Option<String> {
    let title = normalise(title?);
    if title.is_empty() {
        return None;
    }
    Some(format!(
        "{title}|{}",
        first_author.map(normalise).unwrap_or_default()
    ))
}

/// Lowercase, Latin diacritics folded, punctuation dropped, single spaces.
pub(crate) fn normalise(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for character in text.chars().flat_map(char::to_lowercase) {
        match fold(character) {
            Some(replacement) => folded.push_str(replacement),
            None if character.is_alphanumeric() => folded.push(character),
            None => folded.push(' '),
        }
    }
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// ASCII replacement for common accented Latin letters (already lowercase).
pub(crate) fn fold(character: char) -> Option<&'static str> {
    Some(match character {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'č' => "c",
        'ď' | 'đ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' => "i",
        'ł' => "l",
        'ñ' | 'ń' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'œ' => "oe",
        'ř' => "r",
        'ś' | 'š' | 'ş' => "s",
        'ß' => "ss",
        'ť' | 'ţ' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fts_query_quotes_and_prefixes_words() {
        assert_eq!(
            fts_query("dune  herb").as_deref(),
            Some("\"dune\"* \"herb\"*")
        );
        assert_eq!(
            fts_query("a\"b NEAR -x").as_deref(),
            Some("\"a\"\"b\"* \"NEAR\"* \"-x\"*")
        );
        assert_eq!(fts_query("   "), None);
    }

    #[test]
    fn test_normalise_folds_case_accents_and_punctuation() {
        assert_eq!(
            normalise("  L'Œuvre — Émile   ZOLA! "),
            "l oeuvre emile zola"
        );
        assert_eq!(normalise("Straße Łódź"), "strasse lodz");
        assert_eq!(normalise("ベルセルク 1"), "ベルセルク 1");
    }

    #[test]
    fn test_match_key_needs_a_title() {
        assert_eq!(
            match_key(Some("Dune"), Some("Frank Herbert")).as_deref(),
            Some("dune|frank herbert")
        );
        assert_eq!(match_key(Some("Dune"), None).as_deref(), Some("dune|"));
        assert_eq!(match_key(Some(" !? "), Some("x")), None);
        assert_eq!(match_key(None, Some("x")), None);
    }
}
