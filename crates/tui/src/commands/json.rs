//! Minimal JSON writer for `--json` output (no parsing, no extra crate).

use std::fmt::{self, Write};

/// A JSON value. Object keys keep their insertion order.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    /// `null`.
    Null,
    /// `true` / `false`.
    Bool(bool),
    /// Integer.
    Int(i64),
    /// Number; NaN and infinities are written as `null`.
    Float(f64),
    /// String.
    Str(String),
    /// Array.
    Array(Vec<Json>),
    /// Object.
    Object(Vec<(&'static str, Json)>),
}

impl From<bool> for Json {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<i64> for Json {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

impl From<u64> for Json {
    fn from(value: u64) -> Self {
        i64::try_from(value).map_or(Self::Float(value as f64), Self::Int)
    }
}

impl From<f32> for Json {
    fn from(value: f32) -> Self {
        Self::Float(f64::from(value))
    }
}

impl From<&str> for Json {
    fn from(value: &str) -> Self {
        Self::Str(value.to_owned())
    }
}

impl From<String> for Json {
    fn from(value: String) -> Self {
        Self::Str(value)
    }
}

impl<T: Into<Json>> From<Option<T>> for Json {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Null, Into::into)
    }
}

impl<T: Into<Json>> From<Vec<T>> for Json {
    fn from(values: Vec<T>) -> Self {
        Self::Array(values.into_iter().map(Into::into).collect())
    }
}

impl fmt::Display for Json {
    /// Pretty-printed with two-space indentation.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write(formatter, 0)
    }
}

impl Json {
    fn write(&self, out: &mut fmt::Formatter<'_>, depth: usize) -> fmt::Result {
        match self {
            Self::Null => out.write_str("null"),
            Self::Bool(value) => write!(out, "{value}"),
            Self::Int(value) => write!(out, "{value}"),
            Self::Float(value) if value.is_finite() => write!(out, "{value}"),
            Self::Float(_) => out.write_str("null"),
            Self::Str(text) => write_string(out, text),
            Self::Array(items) if items.is_empty() => out.write_str("[]"),
            Self::Array(items) => {
                out.write_char('[')?;
                for (index, item) in items.iter().enumerate() {
                    out.write_str(if index == 0 { "\n" } else { ",\n" })?;
                    indent(out, depth + 1)?;
                    item.write(out, depth + 1)?;
                }
                out.write_char('\n')?;
                indent(out, depth)?;
                out.write_char(']')
            }
            Self::Object(fields) if fields.is_empty() => out.write_str("{}"),
            Self::Object(fields) => {
                out.write_char('{')?;
                for (index, (key, value)) in fields.iter().enumerate() {
                    out.write_str(if index == 0 { "\n" } else { ",\n" })?;
                    indent(out, depth + 1)?;
                    write_string(out, key)?;
                    out.write_str(": ")?;
                    value.write(out, depth + 1)?;
                }
                out.write_char('\n')?;
                indent(out, depth)?;
                out.write_char('}')
            }
        }
    }
}

fn indent(out: &mut fmt::Formatter<'_>, depth: usize) -> fmt::Result {
    (0..depth).try_for_each(|_| out.write_str("  "))
}

fn write_string(out: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    out.write_char('"')?;
    for character in text.chars() {
        match character {
            '"' => out.write_str("\\\"")?,
            '\\' => out.write_str("\\\\")?,
            '\n' => out.write_str("\\n")?,
            '\r' => out.write_str("\\r")?,
            '\t' => out.write_str("\\t")?,
            control if u32::from(control) < 0x20 => {
                write!(out, "\\u{:04x}", u32::from(control))?;
            }
            other => out.write_char(other)?,
        }
    }
    out.write_char('"')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_scalars() {
        assert_eq!(Json::Null.to_string(), "null");
        assert_eq!(Json::from(true).to_string(), "true");
        assert_eq!(Json::from(-3_i64).to_string(), "-3");
        assert_eq!(Json::from(u64::MAX).to_string(), "18446744073709552000");
        assert_eq!(Json::from(7_u64).to_string(), "7");
        assert_eq!(Json::from(1.5_f32).to_string(), "1.5");
        assert_eq!(Json::from(2.0_f32).to_string(), "2");
        assert_eq!(Json::Float(f64::NAN).to_string(), "null");
        assert_eq!(Json::from(None::<String>).to_string(), "null");
    }

    #[test]
    fn test_strings_are_escaped() {
        assert_eq!(
            Json::from("a\"b\\c\nd\te\r\u{1}é").to_string(),
            r#""a\"b\\c\nd\te\r\u0001é""#
        );
    }

    #[test]
    fn test_nested_values_are_indented() {
        let value = Json::Object(vec![
            ("id", Json::Int(1)),
            ("tags", Json::from(vec!["x", "y"])),
            ("empty", Json::Array(Vec::new())),
            ("none", Json::Object(Vec::new())),
        ]);
        assert_eq!(
            value.to_string(),
            "{\n  \"id\": 1,\n  \"tags\": [\n    \"x\",\n    \"y\"\n  ],\n  \"empty\": [],\n  \"none\": {}\n}"
        );
    }
}
