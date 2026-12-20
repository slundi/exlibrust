//! Rewrites the `<metadata>` of an OPF package document with a book's
//! library metadata. Elements the library manages are replaced; everything
//! else (identifiers, contributors, rights, cover meta, unknown metas…) is
//! kept as it was.

use std::collections::{HashMap, HashSet};

use super::xml::{Child, DC, Namespaces, attributes, local_name, read_children, whitespace};

use quick_xml::{
    Reader, Writer,
    escape::escape,
    events::{BytesStart, BytesText, Event},
};

use crate::{BookMetadata, Isbn, metadata::parse_year};

/// Indentation of added elements when the document has none to copy.
const INDENT: &str = "\n    ";
/// `id` of the series collection written for EPUB 3.
const SERIES_ID: &str = "exlibrust-series";

/// Rewritten package document, or why it could not be parsed.
pub(crate) type OpfResult = std::result::Result<Vec<u8>, String>;

/// What happens to a child.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Action {
    Keep,
    Drop,
    /// Keep the element with new text.
    Replace(String),
}

/// What the existing children tell about the managed values to add.
#[derive(Debug, Default)]
struct Found {
    /// The ISBN was written in place, into the package's unique identifier.
    isbn_written: bool,
    /// Text of a dropped publication date of the book's year, re-added
    /// instead of the bare year so a full date survives.
    date: Option<String>,
}

/// Facts from `<package>`.
#[derive(Debug, Default)]
struct Package {
    epub3: bool,
    unique_identifier: Option<String>,
}

/// Replaces the managed metadata of `xml` (an OPF package document) with
/// `metadata`. `modified` (`YYYY-MM-DDThh:mm:ssZ`) updates EPUB 3's
/// `dcterms:modified`.
pub(crate) fn rewrite(xml: &[u8], metadata: &BookMetadata, modified: &str) -> OpfResult {
    let mut reader = Reader::from_reader(xml);
    let mut writer = Writer::new(Vec::with_capacity(xml.len() + 1024));
    let mut namespaces = Namespaces::default();
    let mut package = Package::default();
    let mut done = false;
    loop {
        let event = reader.read_event().map_err(|error| error.to_string())?;
        match event {
            Event::Eof => break,
            Event::Start(ref element) | Event::Empty(ref element)
                if !done && local_name(element) == "package" =>
            {
                namespaces.declare(element);
                let attributes = attributes(element);
                package.epub3 = attributes
                    .get("version")
                    .is_some_and(|version| version.trim().starts_with('3'));
                package.unique_identifier = attributes.get("unique-identifier").cloned();
                write(&mut writer, event)?;
            }
            Event::Start(element) if !done && local_name(&element) == "metadata" => {
                namespaces.declare(&element);
                let (children, trailing, end) = read_children(&mut reader)?;
                let edit = Edit {
                    namespaces: &namespaces,
                    package: &package,
                    metadata,
                    modified,
                };
                edit.write(
                    &mut writer,
                    element.into_owned(),
                    children,
                    trailing,
                    Some(end),
                )?;
                done = true;
            }
            Event::Empty(element) if !done && local_name(&element) == "metadata" => {
                namespaces.declare(&element);
                let edit = Edit {
                    namespaces: &namespaces,
                    package: &package,
                    metadata,
                    modified,
                };
                edit.write(
                    &mut writer,
                    element.into_owned(),
                    Vec::new(),
                    Vec::new(),
                    None,
                )?;
                done = true;
            }
            other => write(&mut writer, other)?,
        }
    }
    if !done {
        return Err("no <metadata> element".to_owned());
    }
    Ok(writer.into_inner())
}

/// The rewrite of one `<metadata>` element.
struct Edit<'context> {
    namespaces: &'context Namespaces,
    package: &'context Package,
    metadata: &'context BookMetadata,
    modified: &'context str,
}

impl Edit<'_> {
    fn write(
        &self,
        writer: &mut Writer<Vec<u8>>,
        mut start: BytesStart<'static>,
        children: Vec<Child>,
        trailing: Vec<Event<'static>>,
        end: Option<Event<'static>>,
    ) -> std::result::Result<(), String> {
        if self.namespaces.dc.is_empty() {
            start.push_attribute(("xmlns:dc", DC));
        }
        let meta_prefix = start
            .name()
            .as_ref()
            .split_once(':')
            .map(|(prefix, _)| format!("{prefix}:"))
            .unwrap_or_default();
        let indent = children
            .last()
            .and_then(|child| child.leading.iter().rev().find_map(whitespace))
            .unwrap_or_else(|| INDENT.to_owned());
        let (actions, found) = self.actions(&children);
        let end = end.unwrap_or_else(|| Event::End(start.to_end().into_owned()));
        write(writer, Event::Start(start))?;
        for (child, action) in children.into_iter().zip(actions) {
            // An empty element has no text to replace: kept as is.
            let action = match action {
                Action::Replace(_) if child.events.len() < 2 => Action::Keep,
                other => other,
            };
            match action {
                Action::Drop => {
                    for event in child.leading {
                        if whitespace(&event).is_none() {
                            write(writer, event)?;
                        }
                    }
                }
                Action::Keep => {
                    for event in child.leading.into_iter().chain(child.events) {
                        write(writer, event)?;
                    }
                }
                Action::Replace(text) => {
                    for event in child.leading {
                        write(writer, event)?;
                    }
                    let mut events = child.events.into_iter();
                    if let Some(first) = events.next() {
                        write(writer, first)?;
                    }
                    write(writer, Event::Text(BytesText::new(&text)))?;
                    if let Some(last) = events.last() {
                        write(writer, last)?;
                    }
                }
            }
        }
        for element in self.additions(&meta_prefix, &found) {
            writer.get_mut().extend_from_slice(indent.as_bytes());
            writer.get_mut().extend_from_slice(element.as_bytes());
        }
        if trailing.is_empty() {
            writer.get_mut().push(b'\n');
        }
        for event in trailing {
            write(writer, event)?;
        }
        write(writer, end)
    }

    /// What to do with each child, and what it found about the values to add.
    fn actions(&self, children: &[Child]) -> (Vec<Action>, Found) {
        let metadata = self.metadata;
        let namespaces = self.namespaces;
        // Refinements (EPUB 3): target id → (property, value).
        let mut refinements: HashMap<&str, Vec<(&str, &str)>> = HashMap::new();
        for child in children.iter().filter(|child| namespaces.is_meta(child)) {
            if let (Some(target), Some(property)) = (child.refines(), child.attribute("property")) {
                refinements
                    .entry(target)
                    .or_default()
                    .push((property, child.text.trim()));
            }
        }
        let refinement = |child: &Child, property: &str| -> Option<String> {
            let id = child.id()?;
            refinements
                .get(id)?
                .iter()
                .find(|(name, _)| *name == property)
                .map(|(_, value)| (*value).to_owned())
        };

        let mut found = Found::default();
        let mut actions: Vec<Action> = children
            .iter()
            .map(|child| {
                let dc = |name| namespaces.is_dc(child, name);
                if dc("title") {
                    keep_unless(metadata.title.is_some())
                } else if dc("creator") {
                    let role = child
                        .attribute_local("role")
                        .map(str::to_owned)
                        .or_else(|| refinement(child, "role"));
                    keep_unless(role.is_none_or(|role| role.trim().eq_ignore_ascii_case("aut")))
                } else if dc("language") {
                    keep_unless(metadata.language.is_some())
                } else if dc("publisher") || dc("description") || dc("subject") {
                    Action::Drop
                } else if dc("date") {
                    self.date_action(child, &mut found)
                } else if dc("identifier") && Isbn::parse(child.text.trim()).is_ok() {
                    let unique = child.id().is_some()
                        && child.id() == self.package.unique_identifier.as_deref();
                    match (&metadata.isbn, unique) {
                        (Some(isbn), true) => {
                            found.isbn_written = true;
                            let urn = child
                                .text
                                .trim()
                                .to_ascii_lowercase()
                                .starts_with("urn:isbn:");
                            Action::Replace(if urn {
                                format!("urn:isbn:{}", isbn.as_isbn13())
                            } else {
                                isbn.as_isbn13().to_owned()
                            })
                        }
                        (None, true) => Action::Keep,
                        (_, false) => Action::Drop,
                    }
                } else if namespaces.is_meta(child) {
                    self.meta_action(child, &refinement)
                } else {
                    Action::Keep
                }
            })
            .collect();

        // Refinements of dropped elements go with them.
        let dropped: HashSet<&str> = children
            .iter()
            .zip(&actions)
            .filter(|(_, action)| **action == Action::Drop)
            .filter_map(|(child, _)| child.id())
            .collect();
        for (child, action) in children.iter().zip(actions.iter_mut()) {
            if namespaces.is_meta(child)
                && child
                    .refines()
                    .is_some_and(|target| dropped.contains(target))
            {
                *action = Action::Drop;
            }
        }
        (actions, found)
    }

    /// Publication dates (EPUB 3's only `dc:date`; EPUB 2 without
    /// `opf:event` or with `opf:event="publication"`) are dropped and one is
    /// added with the other managed elements, so writing twice gives the same
    /// document; the first one of the book's year is remembered to keep its
    /// full date. Other events (modification…) are kept.
    fn date_action(&self, child: &Child, found: &mut Found) -> Action {
        let publication = child
            .attribute_local("event")
            .is_none_or(|event| event.trim().eq_ignore_ascii_case("publication"));
        if !publication {
            return Action::Keep;
        }
        let text = child.text.trim();
        if found.date.is_none()
            && self
                .metadata
                .year
                .is_some_and(|year| parse_year(text) == Some(year))
        {
            found.date = Some(text.to_owned());
        }
        Action::Drop
    }

    fn meta_action(
        &self,
        child: &Child,
        refinement: &dyn Fn(&Child, &str) -> Option<String>,
    ) -> Action {
        if child
            .attribute("name")
            .is_some_and(|name| matches!(name.trim(), "calibre:series" | "calibre:series_index"))
        {
            return Action::Drop;
        }
        match child.attribute("property").map(str::trim) {
            Some("belongs-to-collection")
                if refinement(child, "collection-type").is_none_or(|kind| kind == "series") =>
            {
                Action::Drop
            }
            Some("dcterms:modified") if child.refines().is_none() && self.package.epub3 => {
                Action::Replace(self.modified.to_owned())
            }
            _ => Action::Keep,
        }
    }

    /// New elements, as markup.
    fn additions(&self, meta: &str, found: &Found) -> Vec<String> {
        let metadata = self.metadata;
        let dc = self.namespaces.dc.first().map_or("dc", String::as_str);
        let element =
            |name: &str, text: &str| format!("<{dc}:{name}>{}</{dc}:{name}>", escape(text));
        let mut added = Vec::new();
        if let Some(title) = &metadata.title {
            added.push(element("title", title));
        }
        for (number, author) in metadata.authors.iter().enumerate() {
            let author = escape(author.as_str());
            if self.package.epub3 {
                let id = format!("exlibrust-creator-{}", number + 1);
                added.push(format!("<{dc}:creator id=\"{id}\">{author}</{dc}:creator>"));
                added.push(format!(
                    "<{meta}meta refines=\"#{id}\" property=\"role\" scheme=\"marc:relators\">aut</{meta}meta>"
                ));
            } else if let Some(opf) = self.namespaces.opf.first() {
                added.push(format!(
                    "<{dc}:creator {opf}:role=\"aut\">{author}</{dc}:creator>"
                ));
            } else {
                added.push(format!("<{dc}:creator>{author}</{dc}:creator>"));
            }
        }
        if let Some(language) = &metadata.language {
            added.push(element("language", language));
        }
        if let Some(publisher) = &metadata.publisher {
            added.push(element("publisher", publisher));
        }
        if let Some(year) = metadata.year {
            let date = found.date.clone().unwrap_or_else(|| year.to_string());
            added.push(element("date", &date));
        }
        if let Some(isbn) = metadata.isbn.as_ref().filter(|_| !found.isbn_written) {
            added.push(element(
                "identifier",
                &format!("urn:isbn:{}", isbn.as_isbn13()),
            ));
        }
        if let Some(synopsis) = &metadata.synopsis {
            added.push(element("description", synopsis));
        }
        for tag in &metadata.tags {
            added.push(element("subject", tag));
        }
        if let Some(series) = &metadata.series {
            let series = escape(series.as_str());
            let index = metadata.series_index.map(|index| format!("{index}"));
            if self.package.epub3 {
                added.push(format!(
                    "<{meta}meta property=\"belongs-to-collection\" id=\"{SERIES_ID}\">{series}</{meta}meta>"
                ));
                added.push(format!(
                    "<{meta}meta refines=\"#{SERIES_ID}\" property=\"collection-type\">series</{meta}meta>"
                ));
                if let Some(index) = &index {
                    added.push(format!(
                        "<{meta}meta refines=\"#{SERIES_ID}\" property=\"group-position\">{index}</{meta}meta>"
                    ));
                }
            }
            added.push(format!(
                "<{meta}meta name=\"calibre:series\" content=\"{series}\"/>"
            ));
            if let Some(index) = &index {
                added.push(format!(
                    "<{meta}meta name=\"calibre:series_index\" content=\"{index}\"/>"
                ));
            }
        }
        added
    }
}

fn keep_unless(replaced: bool) -> Action {
    if replaced { Action::Drop } else { Action::Keep }
}

fn write(writer: &mut Writer<Vec<u8>>, event: Event<'_>) -> std::result::Result<(), String> {
    writer.write_event(event).map_err(|error| error.to_string())
}
