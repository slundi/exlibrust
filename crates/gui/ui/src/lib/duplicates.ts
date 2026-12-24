// Duplicates as the duplicates screen shows them: confidence in words,
// quality reasons with their points, facts of a copy, the merge choices and
// what a merge dry run says it would do. As the TUI's duplicates panel
// (crates/tui/src/app/duplicates*.rs).
import type {
  BookId,
  Confidence,
  DuplicateCopy,
  DuplicateGroup,
  FieldName,
  MergeOthers,
  MergePlan,
  QualityReason,
  ScanProgress,
} from "./api";
import { formatSize, plural } from "./format";

/** Field names in the order of the forms. */
const FIELD_LABELS: [FieldName, string][] = [
  ["title", "title"],
  ["authors", "authors"],
  ["series", "series"],
  ["publisher", "publisher"],
  ["year", "year"],
  ["isbn", "ISBN"],
  ["language", "language"],
  ["tags", "tags"],
  ["synopsis", "synopsis"],
];

/** How sure the grouping is, in words. */
export function confidenceName(group: Pick<DuplicateGroup, "confidence" | "similarity">): string {
  switch (group.confidence) {
    case "exact_copy":
      return "Exact copies (same file)";
    case "same_content":
      return group.similarity === null
        ? "Same content"
        : `Same content (${Math.round(group.similarity * 100)} % in common)`;
    case "same_isbn":
      return "Same ISBN";
    case "same_metadata":
      return "Same title, author, volume and language";
    case "doubtful":
      return "Doubtful: an ISBN shared by different volumes";
  }
}

/** The colour role of a confidence: sure, likely or doubtful. */
export function confidenceKind(confidence: Confidence): "success" | "accent" | "warning" {
  switch (confidence) {
    case "exact_copy":
    case "same_content":
      return "success";
    case "same_isbn":
    case "same_metadata":
      return "accent";
    case "doubtful":
      return "warning";
  }
}

/** What a quality reason means, in a few words. */
export function reasonText(reason: QualityReason): string {
  switch (reason.reason) {
    case "metadata":
      return `${reason.filled} of 9 metadata fields, ${reason.locked} edited`;
    case "cover":
      return `cover ${reason.width}×${reason.height}`;
    case "no_cover":
      return "no cover";
    case "page_resolution":
      return `pages ${reason.width}×${reason.height}`;
    case "format":
      return reason.format === "epub" && reason.epub_version !== null
        ? `EPUB ${reason.epub_version}`
        : reason.format.toUpperCase();
    case "table_of_contents":
      return reason.entries === 0 ? "no table of contents" : `table of contents (${plural(reason.entries, "entry")})`;
    case "broken_chapters":
      return `${reason.broken} of ${reason.total} chapters broken`;
    case "missing_file":
      return "file missing";
    case "unreadable":
      return `unreadable: ${reason.message}`;
    case "reading_progress":
      return `read ${Math.round(reason.fraction * 100)} %`;
    case "bookmarks":
      return plural(reason.count, "bookmark");
  }
}

/** Points with their sign ("+4", "-5", "0") and whether they help. */
export function pointsLabel(points: number): { text: string; kind: "success" | "error" | "muted" } {
  if (points > 0) {
    return { text: `+${points}`, kind: "success" };
  }
  return points < 0 ? { text: String(points), kind: "error" } : { text: "0", kind: "muted" };
}

/** Book id, format, size and page count of a copy. */
export function copyFacts(copy: DuplicateCopy): string[] {
  const facts = [`book ${copy.book.id}`];
  const file = copy.book.files[0];
  if (file) {
    facts.push(file.format, formatSize(file.size));
  }
  if (copy.pages !== null) {
    facts.push(plural(copy.pages, "page"));
  }
  return facts;
}

/** `path` relative to the library folder `root` when inside it. */
export function relativePath(path: string, root: string): string {
  const prefix = root.endsWith("/") || root.endsWith("\\") ? root : `${root}/`;
  return path.startsWith(prefix) ? path.slice(prefix.length) : path;
}

/** The kept book and the others of `group`, keeping copy `keep`. */
export function mergeIds(group: DuplicateGroup, keep: number): { keep: BookId; others: BookId[] } | null {
  const kept = group.copies[keep];
  if (!kept) {
    return null;
  }
  const others = group.copies.filter((copy) => copy.book.id !== kept.book.id).map((copy) => copy.book.id);
  return { keep: kept.book.id, others };
}

/** What happens to the books merged into the kept one. */
export interface MergeChoice {
  key: "keep" | "delete" | "attach";
  label: string;
  action: MergeOthers;
}

/** The merge choices, the safest first. */
export const MERGE_CHOICES: MergeChoice[] = [
  { key: "keep", label: "Remove them from the library, keep their files", action: { remove: "keep" } },
  { key: "delete", label: "Remove them and delete their files", action: { remove: "delete" } },
  { key: "attach", label: "Attach their files to the kept book as other formats", action: "attach" },
];

/** What a merge dry run says, one fact a line. */
export function mergeFacts(plan: MergePlan): string[] {
  const facts: string[] = [];
  const filled = FIELD_LABELS.filter(([field]) => plan.filled.includes(field)).map(([, label]) => label);
  if (filled.length > 0) {
    facts.push(`Filled from the others: ${filled.join(", ")}`);
  }
  if (plan.progress_from !== null) {
    facts.push(`Reading position from book ${plan.progress_from}`);
  }
  if (plan.bookmarks > 0) {
    facts.push(`${plural(plan.bookmarks, "bookmark")} moved over`);
  }
  if (plan.cover_from !== null) {
    facts.push(`Cover from book ${plan.cover_from}`);
  }
  if (plan.devices.length > 0) {
    facts.push(`E-reader copies on ${plan.devices.join(", ")}`);
  }
  if (plan.attached.length > 0) {
    facts.push(`${plural(plan.attached.length, "file")} attached as other formats`);
  }
  if (plan.deleted.length > 0) {
    facts.push(`${plural(plan.deleted.length, "file")} deleted from the disk`);
  }
  if (plan.renamed.length > 0) {
    facts.push(`${plural(plan.renamed.length, "file")} renamed after the pattern`);
  }
  if (facts.length === 0) {
    facts.push("Nothing to carry over: the others are only removed");
  }
  return facts;
}

/** The groups without the one holding book `id`. */
export function forgetGroup(groups: readonly DuplicateGroup[], id: BookId): DuplicateGroup[] {
  return groups.filter((group) => group.copies.every((copy) => copy.book.id !== id));
}

/** Progress of a scan in words, and its share done (0 to 1). */
export function scanStage(progress: ScanProgress): { text: string; share: number | null } {
  const share = progress.total > 0 ? Math.min(progress.done / progress.total, 1) : null;
  if (progress.stage === "signatures") {
    return { text: progress.total > 0 ? `Reading ${progress.done} / ${progress.total}` : "Scanning…", share };
  }
  return { text: `Rating copies ${progress.done} / ${progress.total}`, share };
}
