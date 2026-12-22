//! Messages between the UI loop and the worker: [`Request`]s, their
//! [`Response`]s and the data they carry.

use std::{collections::HashMap, fmt, path::PathBuf};

use exlibrust_core::{
    Book, BookId, BookImage, BookMetadata, BookQuery, BookSummary, Bookmark, BookmarkId, BulkEdit,
    Candidate, Chapter, Device, DeviceCopy, Document, DuplicateGroup, FieldSet, FileRename,
    ImportProgress, MergeOthers, MergePlan, Position, Progress, RemoveFiles, SearchHit,
    SendOptions, SendOutcome, SendProgress, SizeEstimate, TocEntry,
    matching::{MatchTarget, Scored},
};
use ratatui::crossterm::event::Event;
use ratatui_image::{
    protocol::Protocol,
    thread::{ResizeResponse, ThreadProtocol},
};

use super::PageView;

/// Everything the UI loop reacts to.
// Each message is moved once through the channel; boxing the large worker
// answers would cost an allocation per message for no measurable gain.
#[allow(clippy::large_enum_variant)]
pub enum Message {
    /// Terminal input (keys, resize).
    Terminal(Event),
    /// The terminal input stream broke: nothing more can be typed.
    InputClosed,
    /// Result of a background request.
    Worker(Response),
}

/// Work asked by the application.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// List books; `generation` lets the application drop stale answers.
    Books {
        /// Increasing request number.
        generation: u64,
        /// Search and sort.
        query: BookQuery,
    },
    /// Full record and cover of one book.
    Book(BookId),
    /// Import files and folders.
    Import {
        /// Files and folders.
        paths: Vec<PathBuf>,
        /// Index them where they are instead of copying them into a
        /// managed library.
        in_place: bool,
    },
    /// Save edited metadata.
    Save {
        /// Edited book.
        id: BookId,
        /// New metadata.
        metadata: Box<BookMetadata>,
        /// Fields to lock.
        lock: FieldSet,
    },
    /// Remove a book.
    Remove {
        /// Book to remove.
        id: BookId,
        /// Whether its files are deleted too.
        files: RemoveFiles,
    },
    /// Write the library metadata into the book's EPUB file.
    WriteMetadata(BookId),
    /// Refresh the missing-file flags.
    CheckFiles,
    /// Bring a referenced library in step with its folder (own
    /// connection, reports [`Response::Progress`] like an import).
    SyncFolder,
    /// Open a book in the reader (it becomes the session).
    Open(BookId),
    /// Read a chapter of the open EPUB.
    Chapter(usize),
    /// Decode an image of the open EPUB for `size` cells (columns, rows).
    EpubImage {
        /// Root-relative location in the EPUB.
        href: String,
        /// Space reserved by the layout.
        size: (u16, u16),
    },
    /// Search the open EPUB.
    Search(String),
    /// Draw pages of the open comic.
    PageView(PageView),
    /// Draw thumbnails of comic pages, each fitting `size` cells.
    Thumbnails {
        /// Page indexes.
        pages: Vec<usize>,
        /// Thumbnail size (columns, rows).
        size: (u16, u16),
    },
    /// Save the reading position.
    SaveProgress {
        /// Book being read.
        id: BookId,
        /// Current place.
        position: Position,
        /// Estimated part read.
        fraction: f32,
    },
    /// Add a bookmark.
    AddBookmark {
        /// Book being read.
        id: BookId,
        /// Bookmarked place.
        position: Position,
        /// Label shown in the list.
        label: String,
    },
    /// Remove a bookmark.
    RemoveBookmark {
        /// Book being read.
        id: BookId,
        /// Bookmark to remove.
        bookmark: BookmarkId,
    },
    /// Close the reader: save the position and drop the session.
    Close {
        /// Book being read.
        id: BookId,
        /// Last place.
        position: Position,
        /// Estimated part read.
        fraction: f32,
    },
    /// Open a web link (`http`, `https`, `mailto`) with the desktop's
    /// default program; answers only on failure.
    OpenUrl(String),
    /// Copy text with a clipboard program (the event loop also sends it to
    /// the terminal, OSC 52); answers nothing.
    Copy(String),
    /// Look for connected e-readers.
    Devices,
    /// Size of a book once prepared for a device.
    Estimate {
        /// Book to send.
        id: BookId,
        /// Target reader.
        device: Box<Device>,
        /// Send options.
        options: SendOptions,
    },
    /// Prepare a book and copy it to a device.
    Send {
        /// Book to send.
        id: BookId,
        /// Title, for messages.
        title: String,
        /// Target reader.
        device: Box<Device>,
        /// Send options.
        options: SendOptions,
    },
    /// Images of a book's EPUB, to choose which ones to send.
    BookImages(BookId),
    /// Draw an image of a book's EPUB, fitting `size` cells.
    ImageThumbnail {
        /// Book.
        id: BookId,
        /// Entry name of the image.
        name: String,
        /// Thumbnail size (columns, rows).
        size: (u16, u16),
    },
    /// Books sent to a device.
    DeviceBooks(Box<Device>),
    /// Delete a book from a device.
    RemoveFromDevice {
        /// Book to delete.
        id: BookId,
        /// Reader holding it.
        device: Box<Device>,
    },
    /// Full records of the marked books, for the bulk edit form.
    MarkedBooks(Vec<BookId>),
    /// Apply the same edit to many books.
    BulkEdit {
        /// Books, in the order used to renumber them.
        ids: Vec<BookId>,
        /// The change.
        edit: Box<BulkEdit>,
    },
    /// Dry run of a rename after the library's pattern.
    PlanRenames {
        /// Books whose files are renamed.
        ids: Vec<BookId>,
        /// Folder for files outside the library (`None`: left in place).
        folder: Option<PathBuf>,
    },
    /// Rename the files of books after the library's pattern.
    Rename {
        /// Books whose files are renamed.
        ids: Vec<BookId>,
        /// Folder for files outside the library (`None`: left in place).
        folder: Option<PathBuf>,
    },
    /// Write the library metadata into the EPUB files of many books.
    WriteMetadataMany(Vec<BookId>),
    /// Look for duplicates over the whole library (signatures of older
    /// books first), on a connection of its own.
    FindDuplicates,
    /// Dry run of a merge.
    PlanMerge {
        /// Book kept.
        keep: BookId,
        /// Books merged into it, in priority order.
        others: Vec<BookId>,
    },
    /// Merge books into one.
    Merge {
        /// Book kept.
        keep: BookId,
        /// Books merged into it, in priority order.
        others: Vec<BookId>,
        /// What happens to them.
        action: MergeOthers,
    },
    /// Never show these books as duplicates of each other again.
    DismissDuplicates(Vec<BookId>),
    /// Ask the online providers for candidates for one book.
    FetchMetadata(BookId),
    /// Download and draw the cover of a candidate.
    CandidateCover {
        /// Book the candidates are for.
        id: BookId,
        /// Position of the candidate in the ranking.
        index: usize,
        /// The candidate.
        candidate: Box<Candidate>,
        /// Cover size (columns, rows).
        size: (u16, u16),
    },
    /// Apply a chosen match (locked fields are kept).
    ApplyMatch {
        /// Book.
        id: BookId,
        /// Metadata from the match.
        metadata: Box<BookMetadata>,
        /// Candidate whose cover replaces the book's thumbnail too (asked
        /// online, off the library thread).
        cover: Option<Box<Candidate>>,
    },
    /// Fill many books from certain matches (same ISBN, or title and
    /// authors), leaving the others alone.
    FetchMany(Vec<BookId>),
    /// Replace the book's cover thumbnail with the candidate's cover.
    ApplyCover {
        /// Book.
        id: BookId,
        /// Candidate with a cover URL.
        candidate: Box<Candidate>,
    },
}

/// Candidates found for one book.
#[derive(Debug)]
pub struct Candidates {
    /// Book.
    pub id: BookId,
    /// What was searched: the book's metadata, kind and volume.
    pub target: MatchTarget,
    /// The book has a cover thumbnail.
    pub has_cover: bool,
    /// Fields the user locked.
    pub locked: FieldSet,
    /// Candidates, best first.
    pub ranked: Vec<Scored>,
    /// The first candidate can be applied without asking.
    pub certain: bool,
    /// Providers that failed, with why.
    pub failures: Vec<String>,
}

/// Outcome of [`Request::FetchMany`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FetchCounts {
    /// Books whose metadata changed.
    pub updated: Vec<BookId>,
    /// Books matched with nothing to change.
    pub unchanged: usize,
    /// Books without a certain match, left for the picker.
    pub unsure: usize,
    /// Covers added to books that had none.
    pub covers: usize,
    /// Books no provider could be asked about (details in the log).
    pub failed: usize,
}

/// Stage of a duplicate scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanStage {
    /// Content signatures of books imported before they existed.
    Signatures,
    /// Opening the files of grouped books to rate each copy.
    Rating,
}

/// An image encoded for the terminal, ready to draw at a fixed size.
pub struct Picture(pub Protocol);

impl fmt::Debug for Picture {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let size = self.0.size();
        write!(formatter, "Picture({}x{})", size.width, size.height)
    }
}

/// A book opened for reading.
#[derive(Debug)]
pub struct OpenedBook {
    /// Book identifier.
    pub id: BookId,
    /// Title shown in the reader.
    pub title: String,
    /// Format-specific content.
    pub content: OpenedContent,
    /// Saved reading position.
    pub progress: Option<Progress>,
    /// Bookmarks, in reading order.
    pub bookmarks: Vec<Bookmark>,
    /// Terminal cell size in pixels (width, height), to size images.
    pub font_size: (u16, u16),
}

/// What the reader needs to know about the opened book.
#[derive(Debug)]
pub enum OpenedContent {
    /// Reflowable book.
    Epub {
        /// Reading order.
        chapters: Vec<Chapter>,
        /// Table of contents.
        toc: Vec<TocEntry>,
    },
    /// Comic or manga.
    Comic {
        /// Number of pages.
        pages: usize,
        /// Manga order.
        right_to_left: bool,
    },
}

/// A chapter ready for layout.
#[derive(Debug)]
pub struct LoadedChapter {
    /// Content.
    pub document: Document,
    /// Pixel size (width, height) of each decodable image, by href.
    pub image_sizes: HashMap<String, (u32, u32)>,
}

/// Answer to a [`Request`].
pub enum Response {
    /// Book list for the request with the same generation.
    Books {
        /// Generation of the request.
        generation: u64,
        /// Matching books, sorted.
        books: Vec<BookSummary>,
    },
    /// Full record and cover (if any) of a book.
    Book {
        /// The book.
        book: Box<Book>,
        /// Cover ready to be resized and drawn.
        cover: Option<ThreadProtocol>,
    },
    /// Import progress.
    Progress(ImportProgress),
    /// Import finished.
    Imported {
        /// Books added.
        added: usize,
        /// Files skipped as duplicates.
        duplicates: usize,
        /// Files that could not be imported (details in the log).
        failures: usize,
    },
    /// Import could not run at all.
    ImportFailed(String),
    /// Metadata saved.
    Saved(BookId),
    /// Book removed.
    Removed(BookId),
    /// Metadata written into the EPUB file at `path`.
    MetadataWritten {
        /// Book.
        id: BookId,
        /// Updated file.
        path: PathBuf,
    },
    /// Missing-file check done.
    Checked {
        /// Files currently missing.
        missing: usize,
        /// Files found again.
        restored: usize,
    },
    /// Library folder sync done.
    Synced(SyncCounts),
    /// A cover was resized for its new area.
    Resized(ResizeResponse),
    /// A book was opened for reading.
    Opened(Box<OpenedBook>),
    /// A chapter of the open EPUB.
    Chapter {
        /// Open book.
        book: BookId,
        /// Chapter index.
        index: usize,
        /// Its content.
        chapter: Box<LoadedChapter>,
    },
    /// An image of the open EPUB (`None` if it cannot be decoded).
    EpubImage {
        /// Open book.
        book: BookId,
        /// Requested image.
        href: String,
        /// Requested size.
        size: (u16, u16),
        /// Encoded image.
        picture: Option<Picture>,
    },
    /// Search results in the open EPUB.
    SearchResults {
        /// Open book.
        book: BookId,
        /// Searched text.
        query: String,
        /// Matches, in reading order.
        hits: Vec<SearchHit>,
    },
    /// Drawn comic pages (`picture` is `None` if a page cannot be decoded).
    PageView {
        /// Open book.
        book: BookId,
        /// Generation of the request.
        generation: u64,
        /// Pages drawn (a landscape page is drawn alone).
        shown: Vec<usize>,
        /// Encoded view.
        picture: Option<Picture>,
        /// Pan increment on each axis, 0 when the view does not overflow.
        pan_step: (f32, f32),
    },
    /// A comic page thumbnail.
    Thumbnail {
        /// Open book.
        book: BookId,
        /// Page index.
        page: usize,
        /// Encoded thumbnail.
        picture: Option<Picture>,
    },
    /// Bookmarks after a change.
    Bookmarks {
        /// Book.
        book: BookId,
        /// All its bookmarks, in reading order.
        bookmarks: Vec<Bookmark>,
    },
    /// Connected e-readers.
    Devices(Vec<Device>),
    /// Answer to [`Request::Estimate`].
    Estimate {
        /// Book.
        id: BookId,
        /// Key of the device.
        device: String,
        /// Options estimated.
        options: SendOptions,
        /// Sizes and whether the device already has this version, or why
        /// the book cannot go there.
        estimate: Result<(SizeEstimate, bool), String>,
        /// Bytes free on the device, when the system can tell.
        free: Option<u64>,
    },
    /// Answer to [`Request::BookImages`].
    BookImages {
        /// Book.
        id: BookId,
        /// Its EPUB images, cover first (empty for comics), or why they
        /// cannot be listed.
        images: Result<Vec<BookImage>, String>,
    },
    /// Answer to [`Request::ImageThumbnail`].
    ImageThumbnail {
        /// Book.
        id: BookId,
        /// Entry name of the image.
        name: String,
        /// Encoded thumbnail (`None` if it cannot be decoded).
        picture: Option<Picture>,
    },
    /// Send progress.
    SendProgress(SendProgress),
    /// A send finished.
    Sent {
        /// Title of the book.
        title: String,
        /// Device label.
        device: String,
        /// Copied, or already there.
        outcome: SendOutcome,
    },
    /// A send failed.
    SendFailed(String),
    /// Books on a device (after a listing or a removal).
    DeviceBooks {
        /// Key of the device.
        device: String,
        /// Its books, by title.
        copies: Vec<DeviceCopy>,
        /// Bytes free on the device, when the system can tell.
        free: Option<u64>,
    },
    /// Full records of the marked books, in the requested order.
    MarkedBooks(Vec<Book>),
    /// A bulk edit was saved.
    BulkEdited {
        /// Edited books.
        ids: Vec<BookId>,
        /// Books whose metadata changed (the others only had fields locked).
        changed: Vec<BookId>,
        /// Library copies renamed after the pattern.
        renamed: usize,
    },
    /// Answer to [`Request::PlanRenames`].
    RenamePlan(Box<RenamePlan>),
    /// Files renamed.
    Renamed(Vec<FileRename>),
    /// Progress of [`Request::WriteMetadataMany`].
    WriteProgress {
        /// Books handled.
        done: usize,
        /// Books to handle.
        total: usize,
    },
    /// [`Request::WriteMetadataMany`] finished.
    MetadataWrittenMany {
        /// Books handled.
        ids: Vec<BookId>,
        /// Files updated.
        written: usize,
        /// Books without an EPUB file on disk.
        skipped: usize,
        /// Files that could not be written (details in the log).
        failed: usize,
    },
    /// Progress of [`Request::FindDuplicates`].
    ScanProgress {
        /// Current stage.
        stage: ScanStage,
        /// Books handled in this stage.
        done: usize,
        /// Books to handle in this stage.
        total: usize,
    },
    /// Groups of duplicates, strongest first.
    Duplicates(Vec<DuplicateGroup>),
    /// The duplicate scan could not run.
    ScanFailed(String),
    /// Answer to [`Request::PlanMerge`].
    MergePlan(Box<MergePlan>),
    /// Books merged.
    Merged(Box<MergePlan>),
    /// Books dismissed as not duplicates.
    Dismissed(Vec<BookId>),
    /// Answer to [`Request::FetchMetadata`].
    Candidates(Box<Candidates>),
    /// [`Request::FetchMetadata`] could not run.
    FetchFailed {
        /// Book.
        id: BookId,
        /// Why.
        message: String,
    },
    /// Answer to [`Request::CandidateCover`].
    CandidateCover {
        /// Book the candidates are for.
        id: BookId,
        /// Position of the candidate in the ranking.
        index: usize,
        /// Encoded cover (`None`: no cover, or it cannot be drawn).
        picture: Option<Picture>,
    },
    /// A match was applied.
    MatchApplied {
        /// Book.
        id: BookId,
        /// Fields that changed.
        changed: FieldSet,
        /// The cover asked for: `None` when none was, otherwise whether it
        /// was applied or why not.
        cover: Option<Result<(), String>>,
    },
    /// Progress of [`Request::FetchMany`].
    FetchProgress {
        /// Books handled.
        done: usize,
        /// Books to handle.
        total: usize,
    },
    /// [`Request::FetchMany`] finished.
    FetchedMany(FetchCounts),
    /// Answer to [`Request::ApplyCover`].
    CoverApplied {
        /// Book.
        id: BookId,
    },
    /// A request failed.
    Failed(String),
}

/// Moves a rename would make, for the preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenamePlan {
    /// Books whose files are renamed.
    pub ids: Vec<BookId>,
    /// Folder for files outside the library the plan was made with.
    pub folder: Option<PathBuf>,
    /// The library's pattern, for the dialog.
    pub pattern: String,
    /// Moves, in order.
    pub renames: Vec<FileRename>,
    /// Files of these books outside the library folder.
    pub referenced: usize,
}

/// Counts of a library folder sync (`Library::sync_folder`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SyncCounts {
    /// New books imported.
    pub added: usize,
    /// New files skipped as duplicates of books already in the library.
    pub duplicates: usize,
    /// Files that could not be imported (details in the log).
    pub failures: usize,
    /// Files still missing.
    pub missing: usize,
    /// Files found again.
    pub restored: usize,
    /// Missing files found elsewhere in the folder and re-linked.
    pub relinked: usize,
}
