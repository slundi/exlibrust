//! Command errors as the front-end receives them: a `{ kind, message }`
//! object. The full `anyhow` chain goes to the log; the front-end shows the
//! short message (the outermost context) and may react to the kind.

use std::fmt;

use exlibrust_core::Error as CoreError;
use serde::Serialize;

/// What went wrong, for the front-end to choose how to react.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// A book, file, chapter or page that does not exist (any more).
    NotFound,
    /// The request or the file is invalid: bad ISBN, pattern, format…
    Invalid,
    /// An online provider failed (network, quota, key) or is offline.
    Online,
    /// The e-reader has not enough free space.
    DeviceFull,
    /// The feature is unavailable in this build or session (no online
    /// access, no open book…).
    Unavailable,
    /// Anything else: database, disk, a crashed task.
    Internal,
}

/// The error of a failed command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommandError {
    /// Category of the failure.
    pub kind: ErrorKind,
    /// Short, human-readable message.
    pub message: String,
}

impl fmt::Display for CommandError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl From<anyhow::Error> for CommandError {
    fn from(error: anyhow::Error) -> Self {
        let kind = kind_of(&error);
        match kind {
            ErrorKind::Internal => log::error!("{error:#}"),
            // Expected: a book without a cover, a stale request…
            ErrorKind::NotFound => log::debug!("{error:#}"),
            _ => log::warn!("{error:#}"),
        }
        Self {
            kind,
            message: error.to_string(),
        }
    }
}

/// An error the GUI itself raises, with its kind (e.g. no open book).
#[derive(Debug)]
pub struct Rejected {
    kind: ErrorKind,
    message: String,
}

impl fmt::Display for Rejected {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Rejected {}

/// An `anyhow` error of `kind` saying `message`.
pub fn reject(kind: ErrorKind, message: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(Rejected {
        kind,
        message: message.into(),
    })
}

/// The kind of the first cause that tells one.
fn kind_of(error: &anyhow::Error) -> ErrorKind {
    error
        .chain()
        .find_map(|cause| {
            if let Some(rejected) = cause.downcast_ref::<Rejected>() {
                return Some(rejected.kind);
            }
            if let Some(core) = cause.downcast_ref::<CoreError>() {
                return Some(core_kind(core));
            }
            cause
                .downcast_ref::<std::io::Error>()
                .filter(|io| io.kind() == std::io::ErrorKind::NotFound)
                .map(|_| ErrorKind::NotFound)
        })
        .unwrap_or(ErrorKind::Internal)
}

fn core_kind(error: &CoreError) -> ErrorKind {
    match error {
        CoreError::BookNotFound(_) | CoreError::PageOutOfRange { .. } => ErrorKind::NotFound,
        CoreError::Io(io) if io.kind() == std::io::ErrorKind::NotFound => ErrorKind::NotFound,
        CoreError::Provider { .. } | CoreError::Http { .. } | CoreError::Offline(_) => {
            ErrorKind::Online
        }
        CoreError::DeviceFull { .. } => ErrorKind::DeviceFull,
        CoreError::FeatureDisabled { .. } => ErrorKind::Unavailable,
        CoreError::UnsupportedFormat(_)
        | CoreError::InvalidIsbn(_)
        | CoreError::Malformed { .. }
        | CoreError::LimitExceeded { .. }
        | CoreError::NotALibrary(_)
        | CoreError::LibraryExists(_)
        | CoreError::UnsupportedSchema { .. }
        | CoreError::InvalidPath(_)
        | CoreError::Config(_)
        | CoreError::Image(_)
        | CoreError::UnsupportedOnDevice { .. }
        | CoreError::InvalidPattern(_)
        | CoreError::FormatConflict { .. }
        | CoreError::MetadataNotWritable(_) => ErrorKind::Invalid,
        _ => ErrorKind::Internal,
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Context;

    use super::*;

    #[test]
    fn test_command_error_shows_the_outermost_context() {
        let error = Err::<(), _>(CoreError::BookNotFound(7))
            .context("cannot open the book")
            .unwrap_err();
        let error = CommandError::from(error);
        assert_eq!(error.kind, ErrorKind::NotFound);
        assert_eq!(error.message, "cannot open the book");
        assert_eq!(
            serde_json::to_value(&error).unwrap(),
            serde_json::json!({ "kind": "not_found", "message": "cannot open the book" })
        );
    }

    #[test]
    fn test_kinds_of_core_and_gui_errors() {
        let kind = |error: anyhow::Error| CommandError::from(error).kind;
        assert_eq!(kind(CoreError::Offline("jikan").into()), ErrorKind::Online);
        assert_eq!(
            kind(
                CoreError::DeviceFull {
                    device: "kobo".into(),
                    needed: 3
                }
                .into()
            ),
            ErrorKind::DeviceFull
        );
        assert_eq!(
            kind(CoreError::InvalidIsbn("12".into()).into()),
            ErrorKind::Invalid
        );
        assert_eq!(
            kind(CoreError::Database("locked".into()).into()),
            ErrorKind::Internal
        );
        assert_eq!(
            kind(std::io::Error::from(std::io::ErrorKind::NotFound).into()),
            ErrorKind::NotFound
        );
        assert_eq!(
            kind(reject(ErrorKind::Unavailable, "no book is open")),
            ErrorKind::Unavailable
        );
        assert_eq!(kind(anyhow::anyhow!("odd")), ErrorKind::Internal);
    }
}
