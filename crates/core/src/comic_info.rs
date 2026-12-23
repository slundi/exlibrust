//! `ComicInfo.xml` (Anansi project schema) parsing.
//!
//! Only flat `<ComicInfo><Field>text</Field>…</ComicInfo>` children are read.
//! quick-xml never expands DTD or custom entities, so entity-expansion
//! attacks ("billion laughs", external entities) have no effect.

use std::collections::HashMap;

use quick_xml::{
    Reader,
    escape::resolve_predefined_entity,
    events::{BytesRef, Event},
};

use crate::{BookMetadata, Isbn, MediaKind, metadata::parse_year};

/// Page turning direction of a comic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum ReadingDirection {
    /// Western comics: next page is on the right.
    #[default]
    LeftToRight,
    /// Manga: next page is on the left.
    RightToLeft,
}

/// The top-level fields of a `ComicInfo.xml`, keyed by element name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ComicInfo {
    fields: HashMap<String, String>,
}

impl ComicInfo {
    /// Parses the document. Unknown elements are ignored; malformed XML is
    /// reported so the caller can log it and fall back to no metadata.
    pub fn parse(xml: &str) -> Result<Self, quick_xml::Error> {
        // No `trim_text`: it would trim each fragment around `&amp;` and eat
        // spaces. Whole values are trimmed once complete instead.
        let mut reader = Reader::from_str(xml.trim_start_matches('\u{feff}'));

        let mut fields = HashMap::new();
        let mut depth = 0_usize;
        let mut current: Option<(String, String)> = None;
        loop {
            match reader.read_event()? {
                Event::Start(element) => {
                    depth += 1;
                    if depth == 2 {
                        let name = element.local_name().as_ref().to_owned();
                        current = Some((name, String::new()));
                    }
                }
                Event::End(_) => {
                    if depth == 2
                        && let Some((name, value)) = current.take()
                        && !value.trim().is_empty()
                    {
                        fields.insert(name, value.trim().to_owned());
                    }
                    depth = depth.saturating_sub(1);
                }
                Event::Text(text) if depth == 2 => {
                    if let Some((_, value)) = &mut current {
                        value.push_str(&text.xml10_content());
                    }
                }
                Event::CData(data) if depth == 2 => {
                    if let Some((_, value)) = &mut current {
                        value.push_str(&data.xml10_content());
                    }
                }
                Event::GeneralRef(reference) if depth == 2 => {
                    if let Some((_, value)) = &mut current
                        && let Some(resolved) = resolve_reference(&reference)
                    {
                        value.push_str(&resolved);
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
        Ok(Self { fields })
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.fields.get(name).map(String::as_str)
    }

    fn list(&self, name: &str) -> impl Iterator<Item = String> + '_ {
        self.get(name)
            .into_iter()
            .flat_map(|value| value.split(','))
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(str::to_owned)
    }

    /// `Manga=Yes` or `Manga=YesAndRightToLeft` marks a manga.
    pub fn media_kind(&self) -> MediaKind {
        match self.get("Manga") {
            Some(value) if value.eq_ignore_ascii_case("yes") => MediaKind::Manga,
            Some(value) if value.eq_ignore_ascii_case("yesandrighttoleft") => MediaKind::Manga,
            _ => MediaKind::Comic,
        }
    }

    /// Only `Manga=YesAndRightToLeft` flips the direction (per the schema).
    pub fn reading_direction(&self) -> ReadingDirection {
        match self.get("Manga") {
            Some(value) if value.eq_ignore_ascii_case("yesandrighttoleft") => {
                ReadingDirection::RightToLeft
            }
            _ => ReadingDirection::LeftToRight,
        }
    }

    /// Maps the fields to [`BookMetadata`].
    pub fn to_metadata(&self) -> BookMetadata {
        let series = self.get("Series").map(str::to_owned);
        let number = self.get("Number").or_else(|| self.get("Volume"));
        let title = self.get("Title").map(str::to_owned).or_else(|| {
            let series = series.as_deref()?;
            Some(number.map_or_else(|| series.to_owned(), |number| format!("{series} #{number}")))
        });

        let mut authors: Vec<String> = self.list("Writer").collect();
        if authors.is_empty() {
            authors = self.list("Penciller").collect();
        }
        let mut tags: Vec<String> = Vec::new();
        for tag in self.list("Genre").chain(self.list("Tags")) {
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }

        BookMetadata {
            title,
            authors,
            synopsis: self.get("Summary").map(str::to_owned),
            isbn: self.get("GTIN").and_then(|gtin| Isbn::parse(gtin).ok()),
            language: self.get("LanguageISO").map(str::to_owned),
            publisher: self.get("Publisher").map(str::to_owned),
            series_index: number.and_then(|number| number.parse().ok()),
            series,
            tags,
            year: self.get("Year").and_then(parse_year),
        }
    }
}

/// Resolves `&amp;`-style predefined entities and `&#38;` character
/// references; anything else (custom DTD entities) is dropped.
fn resolve_reference(reference: &BytesRef<'_>) -> Option<String> {
    if let Ok(Some(character)) = reference.resolve_char_ref() {
        return Some(character.to_string());
    }
    resolve_predefined_entity(reference).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<ComicInfo xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <Title>The Black Swordsman</Title>
  <Series>Berserk</Series>
  <Number>1</Number>
  <Year>1990</Year>
  <Summary>Guts &amp; Puck &#8212; part one.</Summary>
  <Writer>Kentaro Miura</Writer>
  <Penciller>Kentaro Miura</Penciller>
  <Publisher>Hakusensha</Publisher>
  <Genre>Dark Fantasy, Action</Genre>
  <Tags>Seinen, Action</Tags>
  <LanguageISO>ja</LanguageISO>
  <GTIN>978-1-59307-020-5</GTIN>
  <Manga>YesAndRightToLeft</Manga>
  <Pages><Page Image="0" Type="FrontCover"/></Pages>
</ComicInfo>"#;

    #[test]
    fn test_parse_maps_every_field() {
        let info = ComicInfo::parse(FULL).unwrap();
        let metadata = info.to_metadata();
        assert_eq!(metadata.title.as_deref(), Some("The Black Swordsman"));
        assert_eq!(metadata.series.as_deref(), Some("Berserk"));
        assert_eq!(metadata.series_index, Some(1.0));
        assert_eq!(
            metadata.synopsis.as_deref(),
            Some("Guts & Puck — part one.")
        );
        assert_eq!(metadata.authors, ["Kentaro Miura"]);
        assert_eq!(metadata.publisher.as_deref(), Some("Hakusensha"));
        assert_eq!(metadata.tags, ["Dark Fantasy", "Action", "Seinen"]);
        assert_eq!(metadata.language.as_deref(), Some("ja"));
        assert_eq!(metadata.year, Some(1990));
        assert_eq!(metadata.isbn.unwrap().as_isbn13(), "9781593070205");
        assert_eq!(info.media_kind(), MediaKind::Manga);
        assert_eq!(info.reading_direction(), ReadingDirection::RightToLeft);
    }

    #[test]
    fn test_title_falls_back_to_series_and_number() {
        let info = ComicInfo::parse(
            "<ComicInfo><Series>Asterix</Series><Volume>3</Volume><Penciller>Uderzo</Penciller></ComicInfo>",
        )
        .unwrap();
        let metadata = info.to_metadata();
        assert_eq!(metadata.title.as_deref(), Some("Asterix #3"));
        assert_eq!(metadata.series_index, Some(3.0));
        assert_eq!(metadata.authors, ["Uderzo"]);

        let series_only =
            ComicInfo::parse("<ComicInfo><Series>Tintin</Series></ComicInfo>").unwrap();
        assert_eq!(series_only.to_metadata().title.as_deref(), Some("Tintin"));
    }

    #[test]
    fn test_manga_yes_is_left_to_right() {
        let info = ComicInfo::parse("<ComicInfo><Manga>Yes</Manga></ComicInfo>").unwrap();
        assert_eq!(info.media_kind(), MediaKind::Manga);
        assert_eq!(info.reading_direction(), ReadingDirection::LeftToRight);
    }

    #[test]
    fn test_empty_document_is_a_plain_comic() {
        let info = ComicInfo::parse("<ComicInfo/>").unwrap();
        assert_eq!(info.media_kind(), MediaKind::Comic);
        assert_eq!(info.to_metadata(), BookMetadata::default());
    }

    #[test]
    fn test_invalid_gtin_and_number_are_ignored() {
        let info = ComicInfo::parse(
            "<ComicInfo><GTIN>12345</GTIN><Number>Special</Number><Year>-1</Year><Title>X</Title></ComicInfo>",
        )
        .unwrap();
        let metadata = info.to_metadata();
        assert_eq!(metadata.isbn, None);
        assert_eq!(metadata.series_index, None);
        assert_eq!(metadata.year, None);
    }

    #[test]
    fn test_cdata_bom_and_blank_values() {
        let xml = "\u{feff}<ComicInfo><Summary><![CDATA[<b>bold</b>]]></Summary><Title>  </Title></ComicInfo>";
        let metadata = ComicInfo::parse(xml).unwrap().to_metadata();
        assert_eq!(metadata.synopsis.as_deref(), Some("<b>bold</b>"));
        assert_eq!(metadata.title, None);
    }

    #[test]
    fn test_custom_entities_are_not_expanded() {
        let xml = r#"<?xml version="1.0"?>
<!DOCTYPE ComicInfo [<!ENTITY lol "lololololol">]>
<ComicInfo><Title>&lol;&lol;</Title><Summary>a&lt;b</Summary></ComicInfo>"#;
        let metadata = ComicInfo::parse(xml).unwrap().to_metadata();
        assert_eq!(metadata.title, None);
        assert_eq!(metadata.synopsis.as_deref(), Some("a<b"));
    }

    #[test]
    fn test_malformed_xml_returns_error() {
        assert!(ComicInfo::parse("<ComicInfo><Title>x</Series></ComicInfo>").is_err());
    }
}
