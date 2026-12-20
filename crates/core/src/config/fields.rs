//! Span-aware typed accessors over `toml-span` tables, shared by the
//! configuration sections.

use toml_span::{
    Span,
    value::{Table, ValueInner},
};

use crate::{Error, Result};

/// 1-based line and column of a byte offset.
pub(crate) fn position(content: &str, span: Span) -> (usize, usize) {
    let before = &content[..span.start.min(content.len())];
    let line = before.matches('\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .map_or(0, |last| last.chars().count())
        + 1;
    (line, column)
}

/// Typed accessors producing span-located errors.
pub(crate) struct Reader<'content> {
    pub(crate) content: &'content str,
}

impl Reader<'_> {
    pub(crate) fn error(&self, span: Span, message: &str) -> Error {
        let (line, column) = position(self.content, span);
        Error::Config(format!("{line}:{column}: {message}"))
    }

    pub(crate) fn only_keys(
        &self,
        table: &Table<'_>,
        prefix: &str,
        allowed: &[&str],
    ) -> Result<()> {
        match table
            .keys()
            .find(|key| !allowed.contains(&key.name.as_ref()))
        {
            Some(key) => Err(self.error(
                key.span,
                &format!(
                    "unknown key `{prefix}{}` (expected one of: {})",
                    key.name,
                    allowed.join(", ")
                ),
            )),
            None => Ok(()),
        }
    }

    pub(crate) fn table<'table>(
        &self,
        table: &'table Table<'table>,
        key: &str,
    ) -> Result<Option<&'table Table<'table>>> {
        match table.get(key) {
            None => Ok(None),
            Some(value) => match value.as_ref() {
                ValueInner::Table(inner) => Ok(Some(inner)),
                _ => Err(self.error(value.span, &format!("`{key}` must be a table"))),
            },
        }
    }

    pub(crate) fn string<'table>(
        &self,
        table: &'table Table<'table>,
        key: &str,
    ) -> Result<Option<(&'table str, Span)>> {
        match table.get(key) {
            None => Ok(None),
            Some(value) => match value.as_ref() {
                ValueInner::String(text) => Ok(Some((text.as_ref(), value.span))),
                _ => Err(self.error(value.span, &format!("`{key}` must be a string"))),
            },
        }
    }

    pub(crate) fn boolean(&self, table: &Table<'_>, key: &str) -> Result<Option<bool>> {
        match table.get(key) {
            None => Ok(None),
            Some(value) => match value.as_ref() {
                ValueInner::Boolean(flag) => Ok(Some(*flag)),
                _ => Err(self.error(value.span, &format!("`{key}` must be true or false"))),
            },
        }
    }

    /// An integer converted to `T`, at least `minimum`.
    pub(crate) fn integer<T: TryFrom<i64>>(
        &self,
        table: &Table<'_>,
        key: &str,
        minimum: i64,
    ) -> Result<Option<T>> {
        let Some(value) = table.get(key) else {
            return Ok(None);
        };
        let ValueInner::Integer(number) = value.as_ref() else {
            return Err(self.error(value.span, &format!("`{key}` must be an integer")));
        };
        if *number < minimum {
            return Err(self.error(value.span, &format!("`{key}` must be at least {minimum}")));
        }
        T::try_from(*number)
            .map(Some)
            .map_err(|_| self.error(value.span, &format!("`{key}` is too large")))
    }

    /// An array of strings.
    pub(crate) fn strings(&self, table: &Table<'_>, key: &str) -> Result<Option<Vec<String>>> {
        let Some(value) = table.get(key) else {
            return Ok(None);
        };
        let ValueInner::Array(items) = value.as_ref() else {
            return Err(self.error(value.span, &format!("`{key}` must be a list of strings")));
        };
        items
            .iter()
            .map(|item| match item.as_ref() {
                ValueInner::String(text) => Ok(text.to_string()),
                _ => Err(self.error(item.span, &format!("`{key}` must be a list of strings"))),
            })
            .collect::<Result<Vec<_>>>()
            .map(Some)
    }
}
