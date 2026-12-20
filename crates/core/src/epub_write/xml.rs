//! Reading the `<metadata>` element of an OPF package document: namespace
//! prefixes, direct children with their attributes and text.

use std::collections::HashMap;

use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};

/// Dublin Core elements namespace.
pub(super) const DC: &str = "http://purl.org/dc/elements/1.1/";
/// OPF namespace.
const OPF: &str = "http://www.idpf.org/2007/opf";

/// Prefixes bound to the namespaces that matter here.
#[derive(Debug, Default)]
pub(super) struct Namespaces {
    pub(super) dc: Vec<String>,
    pub(super) opf: Vec<String>,
}

impl Namespaces {
    pub(super) fn declare(&mut self, element: &BytesStart<'_>) {
        for (key, value) in attributes(element) {
            if let Some(prefix) = key.strip_prefix("xmlns:") {
                match value.as_str() {
                    DC => self.dc.push(prefix.to_owned()),
                    OPF => self.opf.push(prefix.to_owned()),
                    _ => {}
                }
            }
        }
    }

    pub(super) fn is_dc(&self, child: &Child, local: &str) -> bool {
        child.local == local
            && child.prefix.as_deref().is_some_and(|prefix| {
                self.dc.iter().any(|dc| dc == prefix) || (self.dc.is_empty() && prefix == "dc")
            })
    }

    pub(super) fn is_meta(&self, child: &Child) -> bool {
        child.local == "meta"
            && child
                .prefix
                .as_deref()
                .is_none_or(|prefix| self.opf.iter().any(|opf| opf == prefix))
    }
}

/// One element directly inside `<metadata>`.
pub(super) struct Child {
    /// Whitespace and comments before it.
    pub(super) leading: Vec<Event<'static>>,
    /// Its events, start to end (or a single empty element).
    pub(super) events: Vec<Event<'static>>,
    pub(super) prefix: Option<String>,
    pub(super) local: String,
    /// Attributes by qualified name.
    pub(super) attributes: HashMap<String, String>,
    /// Text content.
    pub(super) text: String,
}

impl Child {
    pub(super) fn attribute(&self, key: &str) -> Option<&str> {
        self.attributes.get(key).map(String::as_str)
    }

    /// The attribute with this local name, whatever its prefix (`opf:role`).
    pub(super) fn attribute_local(&self, local: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key.rsplit(':').next() == Some(local))
            .map(|(_, value)| value.as_str())
    }

    pub(super) fn id(&self) -> Option<&str> {
        self.attribute("id")
    }

    /// The `#id` this meta refines.
    pub(super) fn refines(&self) -> Option<&str> {
        self.attribute("refines")
            .map(|target| target.trim().trim_start_matches('#'))
    }
}

/// Reads the children of `<metadata>` up to its end tag: the children, the
/// events after the last one, and the end tag.
pub(super) fn read_children(
    reader: &mut Reader<&[u8]>,
) -> std::result::Result<(Vec<Child>, Vec<Event<'static>>, Event<'static>), String> {
    let mut children = Vec::new();
    let mut leading = Vec::new();
    loop {
        let event = reader
            .read_event()
            .map_err(|error| error.to_string())?
            .into_owned();
        match event {
            Event::End(_) => return Ok((children, leading, event)),
            Event::Eof => return Err("unclosed <metadata>".to_owned()),
            Event::Empty(ref element) => {
                children.push(child(
                    std::mem::take(&mut leading),
                    element,
                    vec![event.clone()],
                ));
            }
            Event::Start(ref element) => {
                let mut events = vec![event.clone()];
                let mut text = String::new();
                let mut depth = 1usize;
                while depth > 0 {
                    let inner = reader
                        .read_event()
                        .map_err(|error| error.to_string())?
                        .into_owned();
                    match &inner {
                        Event::Start(_) => depth += 1,
                        Event::End(_) => depth -= 1,
                        Event::Text(content) => text.push_str(&content.xml10_content()),
                        Event::CData(content) => text.push_str(&content.xml10_content()),
                        Event::Eof => return Err("unclosed element in <metadata>".to_owned()),
                        _ => {}
                    }
                    events.push(inner);
                }
                let child = child(std::mem::take(&mut leading), element, events);
                children.push(Child { text, ..child });
            }
            other => leading.push(other),
        }
    }
}

fn child(
    leading: Vec<Event<'static>>,
    element: &BytesStart<'_>,
    events: Vec<Event<'static>>,
) -> Child {
    let name = element.name();
    let (prefix, local) = match name.as_ref().split_once(':') {
        Some((prefix, local)) => (Some(prefix.to_owned()), local.to_owned()),
        None => (None, name.as_ref().to_owned()),
    };
    Child {
        leading,
        events,
        prefix,
        local,
        attributes: attributes(element),
        text: String::new(),
    }
}

/// The text of a whitespace-only text event.
pub(super) fn whitespace(event: &Event<'_>) -> Option<String> {
    match event {
        Event::Text(text) => {
            let content = text.xml10_content();
            content.trim().is_empty().then(|| content.into_owned())
        }
        _ => None,
    }
}

pub(super) fn local_name(element: &BytesStart<'_>) -> String {
    element.local_name().as_ref().to_ascii_lowercase()
}

/// Attributes by qualified name (unescaped); malformed ones are skipped.
pub(super) fn attributes(element: &BytesStart<'_>) -> HashMap<String, String> {
    element
        .attributes()
        .flatten()
        .filter_map(|attribute| {
            let value = attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()?;
            Some((attribute.key.as_ref().to_owned(), value.into_owned()))
        })
        .collect()
}
