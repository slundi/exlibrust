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

/** Opaque: bulk edit form values (9.4). */
export type BulkEdit = Record<string, unknown>;

// --- Library ----------------------------------------------------------------

export interface LibraryInfo {
  root: string;
  mode: LibraryMode;
  sync_on_start: boolean;
  online: boolean;
  reader: { max_width: number; margin: number; page_separator: boolean };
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

/** Opaque: a parsed chapter (blocks of styled inlines), rendered in 9.5. */
export type Document = Record<string, unknown>;

export interface SearchHit {
  chapter: number;
  block: number;
  snippet: string;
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
export const saveProgress = (id: BookId, position: Position, fraction: number): Promise<void> =>
  invoke("save_progress", { id, position, fraction });
export const addBookmark = (id: BookId, position: Position, label: string): Promise<Bookmark[]> =>
  invoke("add_bookmark", { id, position, label });
export const removeBookmark = (id: BookId, bookmark: number): Promise<Bookmark[]> =>
  invoke("remove_bookmark", { id, bookmark });
export const closeBook = (id: BookId, position: Position, fraction: number): Promise<void> =>
  invoke("close_book", { id, position, fraction });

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

export interface Candidates {
  id: BookId;
  has_cover: boolean;
  locked: FieldSet;
  certain: number | null;
  failures: string[];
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

/** A detected e-reader; `profile` is opaque until the device panel (9.8). */
export interface Device {
  key: string;
  label: string;
  root: string;
  profile: Record<string, unknown>;
}

export type ImageChoice = "all" | "cover_only" | { only: string[] };

export interface SendOptions {
  optimise: boolean;
  images: ImageChoice;
  force: boolean;
}

export interface Estimate {
  /** Opaque beyond the sizes until the send dialog (9.8). */
  estimate: { original: number; estimated: number; output: BookFormat } | null;
  problem: string | null;
  on_device: boolean;
  free: number | null;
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

export interface DeviceBooks {
  free: number | null;
  copies: { book_id: BookId; title: string | null; path: string; size: number; sent_at: number }[];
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

export interface DuplicateGroup {
  confidence: "doubtful" | "same_metadata" | "same_isbn" | "same_content" | "exact_copy";
  copies: {
    book: Book;
    pages: number | null;
    /** Reasons are tagged by `reason` (`metadata`, `cover`, `format`…). */
    quality: { score: number; reasons: ({ reason: string } & Record<string, unknown>)[] };
  }[];
  similarity: number | null;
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

// --- Binary content (the `exlibrust:` URI scheme) ---------------------------

const resource = (path: string): string => convertFileSrc(path, "exlibrust");

/** Cover thumbnail of a book. */
export const coverUrl = (id: BookId): string => resource(`cover/${id}`);
/** Page `page` of the comic open in the reader. */
export const pageUrl = (id: BookId, page: number): string => resource(`page/${id}/${page}`);
/** A resource of the EPUB open in the reader, by the root-relative href of its chapters. */
export const epubUrl = (id: BookId, href: string): string => resource(`epub/${id}${href}`);
/** Cover of candidate `index` of the last metadata search. */
export const candidateCoverUrl = (index: number): string => resource(`candidate-cover/${index}`);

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
