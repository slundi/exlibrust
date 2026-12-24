// Typed wrappers over the Rust commands (crates/gui/src/commands/). Each
// command must also be listed in main.rs, declared in build.rs and allowed in
// capabilities/. Errors reject with a `CommandError`.
//
// Types follow exlibrust-core's `serde` feature: snake_case field names and
// enum slugs, `Isbn` as its 13 digits, `FieldSet` as a list of field names.
// Types marked "opaque" are passed back unchanged for now; their shape is
// written out with the screen that first reads them (9.4–9.8).
import { Channel, convertFileSrc, invoke } from "@tauri-apps/api/core";

// --- Shared types -----------------------------------------------------------

/** A book container format. */
export type BookFormat = "epub" | "cbz" | "cbr" | "cb7";
/** Book, comic or manga. */
export type MediaKind = "book" | "comic" | "manga";
/** Where the library keeps book files. */
export type LibraryMode = "managed" | "referenced";
/** Catalogue id of a book. */
export type BookId = number;
/** A metadata field name (`title`, `authors`, `isbn`…). */
export type FieldName =
  | "title"
  | "authors"
  | "synopsis"
  | "isbn"
  | "language"
  | "publisher"
  | "series"
  | "tags"
  | "year";
/** A set of fields (locked, changed…). */
export type FieldSet = FieldName[];

/** What a failed command rejects with. */
export interface CommandError {
  kind: "not_found" | "invalid" | "online" | "device_full" | "unavailable" | "internal";
  message: string;
}

/** The answer of a request that newer ones make stale (`value` is `null` then). */
export interface Generated<T> {
  generation: number;
  value: T | null;
}

/** Progress of a job over many books. */
export interface Count {
  done: number;
  total: number;
}

export interface BookMetadata {
  title: string | null;
  authors: string[];
  synopsis: string | null;
  isbn: string | null;
  language: string | null;
  publisher: string | null;
  series: string | null;
  series_index: number | null;
  tags: string[];
  year: number | null;
}

export interface BookFile {
  path: string;
  format: BookFormat;
  size: number;
  hash: string;
  missing: boolean;
  managed: boolean;
}

export interface Book {
  id: BookId;
  metadata: BookMetadata;
  media_kind: MediaKind;
  files: BookFile[];
  locked: FieldSet;
  has_cover: boolean;
  added_at: number;
  updated_at: number;
}

export interface BookSummary {
  id: BookId;
  title: string | null;
  authors: string[];
  series: string | null;
  series_index: number | null;
  language: string | null;
  media_kind: MediaKind;
  format: BookFormat | null;
  missing: boolean;
}

export type SortKey = "title" | "author" | "series" | "added";

export interface BookQuery {
  search: string | null;
  sort: SortKey;
  descending: boolean;
}

export interface FileRename {
  book: BookId;
  from: string;
  to: string;
}

export interface BookPath {
  book: BookId;
  path: string;
}

/** What a bulk edit does to one field. */
export type Edit<T> = "keep" | "clear" | { set: T };

/** A partial edit of many books (see `BulkText` for the form). */
export interface BulkEdit {
  authors: Edit<string[]>;
  series: Edit<string>;
  renumber_from: number | null;
  language: Edit<string>;
  publisher: Edit<string>;
  year: Edit<number>;
  tags: Edit<string[]>;
  remove_tags: string[];
  add_tags: string[];
}

/** `[colours]` roles as CSS colours; `null` keeps the GUI default. */
export interface CssColours {
  accent: string | null;
  success: string | null;
  warning: string | null;
  error: string | null;
  muted: string | null;
  selection: string | null;
}

// --- Library ----------------------------------------------------------------

export interface LibraryInfo {
  root: string;
  mode: LibraryMode;
  sync_on_start: boolean;
  online: boolean;
  /** `[online] offline`: providers answer from the cache only. */
  offline: boolean;
  reader: { max_width: number; margin: number; page_separator: boolean };
  colours: CssColours;
}

export interface BulkEdited {
  changed: BookId[];
  renamed: FileRename[];
}

export interface FilesChecked {
  missing: BookPath[];
  restored: BookPath[];
}

export interface RenamePlan {
  pattern: string;
  renames: FileRename[];
  referenced: number;
}

export interface WriteCounts {
  written: number;
  skipped: number;
  failed: number;
}

export const libraryInfo = (): Promise<LibraryInfo> => invoke("library_info");
export const books = (query: BookQuery, generation: number): Promise<Generated<BookSummary[]>> =>
  invoke("books", { query, generation });
export const book = (id: BookId): Promise<Book> => invoke("book", { id });
export const saveMetadata = (id: BookId, metadata: BookMetadata, locked: FieldSet): Promise<void> =>
  invoke("save_metadata", { id, metadata, locked });
export const setLocked = (id: BookId, locked: FieldSet): Promise<void> =>
  invoke("set_locked", { id, locked });
export const bulkEdit = (ids: BookId[], edit: BulkEdit): Promise<BulkEdited> =>
  invoke("bulk_edit", { ids, edit });
export const removeBook = (id: BookId, files: "keep" | "delete"): Promise<void> =>
  invoke("remove_book", { id, files });
export const checkFiles = (): Promise<FilesChecked> => invoke("check_files");
export const renamePreview = (ids: BookId[], folder: string | null): Promise<RenamePlan> =>
  invoke("rename_preview", { ids, folder });
export const renameFiles = (ids: BookId[], folder: string | null): Promise<FileRename[]> =>
  invoke("rename_files", { ids, folder });
export const writeMetadata = (id: BookId): Promise<string> => invoke("write_metadata", { id });
export const writeMetadataMany = (
  ids: BookId[],
  progress: (count: Count) => void,
): Promise<WriteCounts> => invoke("write_metadata_many", { ids, onProgress: new Channel(progress) });

// --- Detail pane and edit forms ---------------------------------------------

/** A field of the edit forms. */
export type FormField =
  | "title"
  | "authors"
  | "series"
  | "number"
  | "language"
  | "publisher"
  | "year"
  | "isbn"
  | "tags"
  | "synopsis"
  | "add_tags"
  | "remove_tags";

/** An invalid field and why (the message names the field). */
export interface FieldError {
  field: FormField;
  message: string;
}

/** A book's metadata as the edit form shows it (lists `;`-separated). */
export interface MetadataText {
  title: string;
  authors: string;
  series: string;
  number: string;
  language: string;
  publisher: string;
  year: string;
  isbn: string;
  tags: string;
  synopsis: string;
}

export interface BookDetail {
  book: Book;
  /** The synopsis parsed into blocks: render it, never as HTML. */
  synopsis: Document | null;
  text: MetadataText;
}

/** The values every selected book shares (`null`: they differ). */
export interface SharedText {
  authors: string | null;
  series: string | null;
  language: string | null;
  publisher: string | null;
  year: string | null;
  tags: string | null;
}

/** A bulk edit form, validated by core. */
export interface BulkText {
  authors: Edit<string>;
  series: Edit<string>;
  renumber_from: string;
  language: Edit<string>;
  publisher: Edit<string>;
  year: Edit<string>;
  tags: Edit<string>;
  add_tags: string;
  remove_tags: string;
}

export const bookDetail = (id: BookId): Promise<BookDetail> => invoke("book_detail", { id });
export const checkEdit = (id: BookId, text: MetadataText): Promise<FieldError[]> =>
  invoke("check_edit", { id, text });
/** Saves an edit; the locked fields become `locked` plus the changed ones. */
export const saveEdit = (id: BookId, text: MetadataText, locked: FieldSet): Promise<Book> =>
  invoke("save_edit", { id, text, locked });
export const bulkShared = (ids: BookId[]): Promise<SharedText> => invoke("bulk_shared", { ids });
export const checkBulk = (text: BulkText): Promise<FieldError[]> => invoke("check_bulk", { text });
/** Applies the bulk form to `ids`, in this order (the renumbering order). */
export const saveBulk = (ids: BookId[], text: BulkText): Promise<BulkEdited> =>
  invoke("save_bulk", { ids, text });
export const removeBooks = (ids: BookId[], files: "keep" | "delete"): Promise<number> =>
  invoke("remove_books", { ids, files });

// --- Import -----------------------------------------------------------------

export interface ImportProgress {
  stage: "scanning" | "reading" | "saving";
  done: number;
  total: number;
}

export interface Imported {
  added: BookId[];
  duplicates: {
    path: string;
    existing: BookId;
    reason: "same_file" | "same_isbn" | "same_title_and_author";
  }[];
  failures: { path: string; error: string }[];
}

export interface Synced {
  import: Imported;
  missing: BookPath[];
  restored: number;
  relinked: BookPath[];
}

export const importBooks = (
  paths: string[],
  inPlace: boolean,
  progress: (progress: ImportProgress) => void,
): Promise<Imported> => invoke("import_books", { paths, inPlace, onProgress: new Channel(progress) });
export const syncFolder = (progress: (progress: ImportProgress) => void): Promise<Synced> =>
  invoke("sync_folder", { onProgress: new Channel(progress) });
/** Native picker (empty when cancelled). */
export const pickImportPaths = (pick: "files" | "folders"): Promise<string[]> =>
  invoke("pick_import_paths", { pick });

/** One folder (`null` when cancelled). */
export const pickFolder = (title: string): Promise<string | null> =>
  invoke("pick_folder", { title });

/** Files dragged over or dropped on the window. */
export type DropEvent =
  | { kind: "enter"; paths: string[] }
  | { kind: "leave" }
  | { kind: "drop"; paths: string[] };

/** Reports drags and drops on the window (one watcher at a time). */
export const watchDrops = (listener: (event: DropEvent) => void): Promise<void> =>
  invoke("watch_drops", { onDrop: new Channel(listener) });

// --- Reader -----------------------------------------------------------------

export interface Position {
  chapter: number;
  offset: number;
}

export interface Progress {
  position: Position;
  fraction: number;
  updated_at: number;
}

export interface Bookmark {
  id: number;
  position: Position;
  label: string;
  created_at: number;
}

export interface Chapter {
  href: string;
  title: string | null;
  size: number;
}

export interface TocEntry {
  label: string;
  depth: number;
  chapter: number | null;
  fragment: string | null;
}

export type OpenedContent =
  | { kind: "epub"; chapters: Chapter[]; toc: TocEntry[] }
  | { kind: "comic"; pages: number; right_to_left: boolean };

export interface OpenedBook {
  id: BookId;
  title: string;
  content: OpenedContent;
  progress: Progress | null;
  bookmarks: Bookmark[];
}

export interface TextStyle {
  bold: boolean;
  italic: boolean;
  code: boolean;
  strike: boolean;
  underline: boolean;
  superscript: boolean;
  subscript: boolean;
}

export interface Inline {
  text: string;
  style: TextStyle;
  link: string | null;
}

export type BlockKind =
  | "paragraph"
  | "preformatted"
  | "rule"
  | { heading: number }
  | { list_item: { marker: string | null } }
  | { image: { href: string; alt: string } }
  | { table: { rows: { header: boolean; cells: string[] }[] } };

export interface Block {
  kind: BlockKind;
  content: Inline[];
  list_depth: number;
  quote_depth: number;
}

/** A parsed chapter or synopsis: blocks of styled inlines (never raw HTML). */
export interface Document {
  blocks: Block[];
  anchors: Record<string, number>;
  truncated: boolean;
}

export interface SearchHit {
  chapter: number;
  block: number;
  snippet: string;
}

/** Where a query matches in a block: character ranges (code points) of its text. */
export interface BlockMatches {
  block: number;
  ranges: { start: number; end: number }[];
}

export interface Spread {
  pages: number[];
  next: number | null;
  previous: number | null;
}

export type Link =
  | { kind: "chapter"; index: number; fragment: string | null }
  | { kind: "web"; url: string }
  | { kind: "other" };

export const openBook = (id: BookId): Promise<OpenedBook> => invoke("open_book", { id });
export const readChapter = (id: BookId, index: number): Promise<Document> =>
  invoke("read_chapter", { id, index });
export const searchBook = (
  id: BookId,
  query: string,
  generation: number,
): Promise<Generated<SearchHit[]>> => invoke("search_book", { id, query, generation });
/** Where `query` matches in a chapter, to highlight it. */
export const chapterMatches = (id: BookId, index: number, query: string): Promise<BlockMatches[]> =>
  invoke("chapter_matches", { id, index, query });
export const comicSpread = (
  id: BookId,
  page: number,
  double: boolean,
  generation: number,
): Promise<Generated<Spread>> => invoke("comic_spread", { id, page, double, generation });
export const followLink = (id: BookId, chapter: number, href: string): Promise<Link> =>
  invoke("follow_link", { id, chapter, href });
/** Opens an http, https or mailto URL in the default program. */
export const openUrl = (url: string): Promise<void> => invoke("open_url", { url });
/** Saves the place; `within` is the part of the chapter read (0 to 1, a comic is one chapter). */
export const saveProgress = (id: BookId, position: Position, within: number): Promise<void> =>
  invoke("save_progress", { id, position, within });
export const addBookmark = (id: BookId, position: Position, label: string): Promise<Bookmark[]> =>
  invoke("add_bookmark", { id, position, label });
export const removeBookmark = (id: BookId, bookmark: number): Promise<Bookmark[]> =>
  invoke("remove_bookmark", { id, bookmark });
/** Saves the place (as `saveProgress`) and closes the book. */
export const closeBook = (id: BookId, position: Position, within: number): Promise<void> =>
  invoke("close_book", { id, position, within });

// --- Online metadata --------------------------------------------------------

export interface Candidate {
  provider: string;
  provider_id: string;
  metadata: BookMetadata;
  cover_url: string | null;
}

export interface Scored {
  candidate: Candidate;
  score: {
    total: number;
    isbn: boolean | null;
    title: number;
    authors: number | null;
    year: number | null;
    volume: boolean | null;
  };
  priority: number;
}

/** What a metadata search looked for. */
export type SearchQuery = { isbn: string } | { text: { title: string; author: string | null } };

export interface Candidates {
  id: BookId;
  has_cover: boolean;
  locked: FieldSet;
  certain: number | null;
  /** `null`: the book has no ISBN, title or series to search. */
  query: SearchQuery | null;
  /** Providers that failed, as "provider: cause". */
  failures: string[];
  /** Providers suited to the book left out for want of an API key. */
  missing_key: string[];
  ranked: Scored[];
}

export interface MatchPreview {
  metadata: BookMetadata;
  changed: FieldSet;
  cover: number | null;
}

export interface MatchApplied {
  changed: FieldSet;
  cover_added: boolean;
  cover_error: string | null;
}

export interface FetchCounts {
  updated: BookId[];
  covers: number;
  unchanged: number;
  unsure: number;
  failed: number;
}

export const fetchCandidates = (id: BookId): Promise<Candidates> =>
  invoke("fetch_candidates", { id });
export const previewMatch = (id: BookId, index: number): Promise<MatchPreview> =>
  invoke("preview_match", { id, index });
export const applyMatch = (id: BookId, index: number): Promise<MatchApplied> =>
  invoke("apply_match", { id, index });
export const applyCandidateCover = (id: BookId, index: number): Promise<void> =>
  invoke("apply_candidate_cover", { id, index });
export const fetchMetadataMany = (
  ids: BookId[],
  progress: (count: Count) => void,
): Promise<FetchCounts> => invoke("fetch_metadata_many", { ids, onProgress: new Channel(progress) });

// --- Devices ----------------------------------------------------------------

/** What a reader accepts and how books are prepared for it. */
export interface DeviceProfile {
  name: string;
  width: number;
  height: number;
  colour: boolean;
  formats: BookFormat[];
  folder: string;
  markers: string[];
  /** Fixed mount point (a profile with `path`), `null` for detected readers. */
  path: string | null;
  image_format: "jpeg" | "png";
  jpeg_quality: number;
  grey_levels: number;
}

/** A detected e-reader, or a profile with a fixed path. */
export interface Device {
  /** `profile:label`, what the library remembers copies by. */
  key: string;
  label: string;
  root: string;
  profile: DeviceProfile;
}

export type ImageChoice = "all" | "cover_only" | { only: string[] };

export interface SendOptions {
  optimise: boolean;
  images: ImageChoice;
  force: boolean;
}

export interface Estimate {
  /** Bytes before and after preparation; `null` when the book cannot be sent there. */
  estimate: { original: number; estimated: number } | null;
  /** Why the book cannot be sent there. */
  problem: string | null;
  /** The device already has this version. */
  on_device: boolean;
  /** Free bytes on the device. */
  free: number | null;
  /** The estimate fits in the free space, with the margin a send keeps. */
  fits: boolean;
}

export interface BookImage {
  name: string;
  media_type: string;
  size: number;
  cover: boolean;
}

export interface SendProgress {
  stage: "preparing" | "copying";
  done: number;
  total: number;
}

export interface Sent {
  path: string;
  size: number | null;
}

/** A book copied to a device (`path` relative to its root). */
export interface DeviceCopy {
  book_id: BookId;
  title: string | null;
  path: string;
  size: number;
  sent_at: number;
}

export interface DeviceBooks {
  free: number | null;
  copies: DeviceCopy[];
}

export const devices = (): Promise<Device[]> => invoke("devices");
export const estimateSend = (id: BookId, device: Device, options: SendOptions): Promise<Estimate> =>
  invoke("estimate_send", { id, device, options });
export const bookImages = (id: BookId): Promise<BookImage[]> => invoke("book_images", { id });
export const sendBook = (
  id: BookId,
  device: Device,
  options: SendOptions,
  progress: (progress: SendProgress) => void,
): Promise<Sent> => invoke("send_book", { id, device, options, onProgress: new Channel(progress) });
export const deviceBooks = (device: Device): Promise<DeviceBooks> =>
  invoke("device_books", { device });
export const removeFromDevice = (id: BookId, device: Device): Promise<DeviceBooks> =>
  invoke("remove_from_device", { id, device });

// --- Duplicates -------------------------------------------------------------

export interface ScanProgress {
  stage: "signatures" | "rating";
  done: number;
  total: number;
}

/** How sure a group of duplicates is. */
export type Confidence = "doubtful" | "same_metadata" | "same_isbn" | "same_content" | "exact_copy";

/** Something that makes a copy better or worse than another. */
export type QualityReason =
  | { reason: "metadata"; filled: number; locked: number }
  | { reason: "cover"; width: number; height: number }
  | { reason: "no_cover" }
  | { reason: "page_resolution"; width: number; height: number }
  | { reason: "format"; format: BookFormat; epub_version: number | null }
  | { reason: "table_of_contents"; entries: number }
  | { reason: "broken_chapters"; broken: number; total: number }
  | { reason: "missing_file" }
  | { reason: "unreadable"; message: string }
  | { reason: "reading_progress"; fraction: number }
  | { reason: "bookmarks"; count: number };

/** One book of a group. */
export interface DuplicateCopy {
  book: Book;
  pages: number | null;
  quality: { score: number; reasons: QualityReason[] };
}

export interface DuplicateGroup {
  confidence: Confidence;
  /** Best quality first: the first one is the copy to keep. */
  copies: DuplicateCopy[];
  /** Lowest content similarity (0 to 1) of the group, `null` without content links. */
  similarity: number | null;
  /** Points of each reason of each copy, in the same order. */
  points: number[][];
}

export type MergeOthers = { remove: "keep" | "delete" } | "attach";

export interface MergePlan {
  keep: BookId;
  removed: BookId[];
  metadata: BookMetadata;
  filled: FieldSet;
  progress_from: BookId | null;
  bookmarks: number;
  devices: string[];
  cover_from: BookId | null;
  attached: string[];
  deleted: string[];
  renamed: FileRename[];
}

export const scanDuplicates = (progress: (progress: ScanProgress) => void): Promise<DuplicateGroup[]> =>
  invoke("scan_duplicates", { onProgress: new Channel(progress) });
export const planMerge = (keep: BookId, others: BookId[], action: MergeOthers): Promise<MergePlan> =>
  invoke("plan_merge", { keep, others, action });
export const mergeBooks = (keep: BookId, others: BookId[], action: MergeOthers): Promise<MergePlan> =>
  invoke("merge_books", { keep, others, action });
export const dismissDuplicates = (ids: BookId[]): Promise<number> =>
  invoke("dismiss_duplicates", { ids });

// --- Settings ---------------------------------------------------------------

/** The configuration file. */
export interface SettingsFile {
  path: string;
  exists: boolean;
}

/** What a reload of the configuration did. */
export interface Reloaded {
  /** The settings to apply again (theme, reader layout). */
  info: LibraryInfo;
  /** Changed sections that apply at the next start only. */
  restart: ("library" | "import" | "online")[];
}

export const settingsFile = (): Promise<SettingsFile> => invoke("settings_file");
/** Opens the configuration file in the default editor. */
export const openSettings = (): Promise<void> => invoke("open_settings");
/** Reads the configuration again; rejects with `path:line:column: …` when invalid. */
export const reloadSettings = (): Promise<Reloaded> => invoke("reload_settings");

// --- Files given to the application -------------------------------------------

/** The catalogued book a file is. */
export interface FileBook {
  id: BookId;
  format: BookFormat | null;
  title: string | null;
}

/** Calls `onOpen` with the book files given to the application (command line, file manager, a second launch). */
export const watchOpenFiles = (onOpen: (paths: string[]) => void): Promise<void> =>
  invoke("watch_open_files", { onOpen: new Channel(onOpen) });
/** The catalogued book with the content of `path`, `null` when it is not in the library. */
export const fileBook = (path: string): Promise<FileBook | null> => invoke("file_book", { path });

// --- Binary content (the `exlibrust:` URI scheme) ---------------------------

const resource = (path: string): string => convertFileSrc(path, "exlibrust");

/** Cover thumbnail of a book; bump `version` after the cover changed. */
export const coverUrl = (id: BookId, version = 0): string =>
  `${resource(`cover/${id}`)}?v=${version}`;
/** Page `page` of the comic open in the reader. */
export const pageUrl = (id: BookId, page: number): string => resource(`page/${id}/${page}`);
/** A small JPEG of page `page` of the comic open in the reader (page strip). */
export const pageThumbnailUrl = (id: BookId, page: number): string => resource(`page-thumbnail/${id}/${page}`);
/** A resource of the EPUB open in the reader, by the root-relative href of its chapters. */
export const epubUrl = (id: BookId, href: string): string => resource(`epub/${id}${href}`);
/** Cover of candidate `index` of the last metadata search (bump `search` on each new one). */
export const candidateCoverUrl = (index: number, search = 0): string =>
  `${resource(`candidate-cover/${index}`)}?search=${search}`;

/** A small JPEG of image `name` (entry name) of a book's EPUB. */
export const bookImageUrl = (id: BookId, name: string): string => resource(`book-image/${id}/${name}`);

// --- About ------------------------------------------------------------------

/** Answer of the `about` command. */
export interface About {
  name: string;
  version: string;
  formats: BookFormat[];
}

/** Name, version and supported formats of the running build. */
export function about(): Promise<About> {
  return invoke<About>("about");
}
