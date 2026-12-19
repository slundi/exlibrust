//! Core library of exlibrust: formats, metadata model, ISBN handling and the
//! traits that format readers and online metadata providers implement.
//!
//! Front-ends (`exlibrust-tui`, and later `exlibrust-gui`) depend on this
//! crate only; it never touches the terminal or a window.
#![warn(missing_docs)]

pub mod error;
pub mod format;
pub mod isbn;
pub mod metadata;
pub mod provider;
pub mod record;

pub use error::{Error, Result};
pub use format::BookFormat;
pub use isbn::Isbn;
pub use metadata::{BookMetadata, Cover, MediaKind};
pub use provider::{Candidate, CommentProvider, CoverProvider, SearchProvider, SearchQuery};
pub use record::BookRecord;
