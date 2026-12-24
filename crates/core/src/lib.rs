//! Core library of exlibrust: formats, metadata model, ISBN handling and the
//! traits that format readers and online metadata providers implement.
//!
//! Front-ends (`exlibrust-tui`, and later `exlibrust-gui`) depend on this
//! crate only; it never touches the terminal or a window.
//!
//! # Cargo features
//!
//! - `cbr` (default): CBR support through the `unrar` crate, which bundles
//!   the UnRAR C++ source under the non-free unRAR licence.
//! - `serde`: `Serialize` / `Deserialize` on the data types front-ends send
//!   over IPC (books, metadata, candidates, duplicate groups, devices,
//!   reading positions, chapter documents…); enums are `snake_case` slugs,
//!   [`Isbn`] its 13 digits, [`FieldSet`] a list of field names.
//!
//! # Overview
//!
//! - [`open`] reads any supported file into a [`BookRecord`] (metadata, cover);
//! - [`Library`] is the catalogue: [`Library::import`], [`Library::books`],
//!   metadata edits with [`FieldSet`] locks, written back into EPUB files
//!   with [`Library::write_metadata_to_file`];
//! - [`device`] finds mounted e-readers, and [`Library::send_to_device`]
//!   prepares (format, images) and copies books to them;
//! - [`Provider`] searches online databases (OpenLibrary, Google Books, Comic
//!   Vine, AniList, MangaDex, Jikan) for the metadata and cover of a book;
//! - [`matching`] scores their candidates against a book, picks one when the
//!   match is certain and merges the agreeing ones
//!   ([`matching::BookFetch`] decides, [`Library::apply_match`] applies);
//! - [`spread`] pairs comic pages into double-page spreads;
//! - [`http`] is the HTTP client of the online metadata providers (retries,
//!   rate limits, on-disk cache);
//! - [`Config`] loads the user configuration.
#![warn(missing_docs)]

mod archive;
pub mod comic;
mod comic_info;
pub mod config;
pub mod device;
pub mod document;
pub mod epub;
pub mod epub_content;
mod epub_write;
pub mod error;
pub mod format;
pub mod http;
pub mod isbn;
pub mod library;
pub mod limits;
pub mod link;
pub mod log_file;
pub mod matching;
pub mod metadata;
pub mod provider;
pub mod record;
pub mod sort;
pub mod spread;
mod xhtml;

pub use comic::{ComicRecord, Page};
pub use comic_info::ReadingDirection;
pub use config::{Config, ReaderOptions};
pub use device::{
    BookImage, Device, DeviceProfile, ImageChoice, ImageFormat, SendOptions, SendProgress,
    SendStage, SizeEstimate,
};
pub use document::{
    Block, BlockKind, BlockMatches, Document, DocumentMatch, Inline, TableRow, TextStyle,
};
pub use epub::EpubRecord;
pub use epub_content::{Chapter, SearchHit, TocEntry, reading_fraction};
pub use epub_write::write_epub_metadata;
pub use error::{Error, Result};
pub use format::BookFormat;
pub use http::{HttpClient, HttpOptions};
pub use isbn::Isbn;
pub use library::{
    AppliedMatch, Book, BookFile, BookId, BookQuery, BookSummary, Bookmark, BookmarkId, BulkEdit,
    BulkEditReport, Confidence, CopyCheck, DeviceCopy, Duplicate, DuplicateCopy, DuplicateGroup,
    DuplicateReason, FieldSet, FileCheck, FileRename, ImportCheck, ImportFailure, ImportOptions,
    ImportProgress, ImportReport, ImportStage, Library, LibraryMode, MergeOthers, MergePlan,
    Pattern, Placeholder, Position, Progress, Quality, QualityReason, RemoveFiles, RenameOptions,
    Repeated, ScanStage, SendOutcome, SortKey, SyncReport, thumbnail_jpeg,
};
pub use limits::Limits;
pub use link::{LinkTarget, resolve_link};
pub use metadata::{BookMetadata, Cover, MediaKind};
pub use provider::{
    ApiKeys, Candidate, CommentProvider, CoverProvider, Provider, SearchProvider, SearchQuery,
};
pub use record::{AnyRecord, BookRecord, open, open_with_limits};
pub use sort::natural_cmp;
pub use spread::{Spreads, is_right_to_left, shown_count, spread_start};

/// The example of the crate's README (its crates.io page), compiled by
/// `cargo test --doc`.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
