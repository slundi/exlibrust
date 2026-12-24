// Online metadata as shown by the fetch dialogs: provider names, score
// reasons, the fields a match results in (changed and locked ones marked),
// what was searched, providers left out and the summary of a fetch on many
// books. As the TUI picker (crates/tui/src/app/fetch_view.rs).
import type {
  BookMetadata,
  Candidate,
  FetchCounts,
  FieldName,
  FieldSet,
  MatchApplied,
  Scored,
  SearchQuery,
} from "./api";
import { plural, seriesLabel } from "./format";

const PROVIDERS: Record<string, string> = {
  openlibrary: "OpenLibrary",
  googlebooks: "Google Books",
  comicvine: "Comic Vine",
  anilist: "AniList",
  mangadex: "MangaDex",
  jikan: "MyAnimeList",
};

/** The `[online]` setting holding the API key of a provider. */
const KEY_SETTINGS: Record<string, string> = {
  comicvine: "comic_vine_key",
  googlebooks: "google_books_key",
};

/** Display name of a provider slug (unknown ones unchanged). */
export function providerName(provider: string): string {
  return PROVIDERS[provider] ?? provider;
}

/** A 0–1 similarity as a whole percentage ("92%"). */
export function percent(value: number): string {
  return `${Math.round(value * 100)}%`;
}

/** What a score rests on: similarities, then ISBN and volume agreement. */
export function scoreReasons(score: Scored["score"]): string[] {
  const reasons = [`title ${percent(score.title)}`];
  if (score.authors !== null) {
    reasons.push(`authors ${percent(score.authors)}`);
  }
  if (score.year !== null) {
    reasons.push(`year ${percent(score.year)}`);
  }
  if (score.isbn !== null) {
    reasons.push(score.isbn ? "same ISBN" : "other ISBN");
  }
  if (score.volume === false) {
    reasons.push("other volume");
  }
  return reasons;
}

/** The title of a candidate, else its series. */
export function candidateTitle(candidate: Candidate): string {
  return candidate.metadata.title?.trim() || candidate.metadata.series?.trim() || "Untitled";
}

/** What was searched, in a sentence. */
export function queryText(query: SearchQuery | null): string {
  if (query === null) {
    return "Nothing to search: the book has no ISBN, title or series.";
  }
  if ("isbn" in query) {
    return `Searched ISBN ${query.isbn}`;
  }
  const { title, author } = query.text;
  return author ? `Searched “${title}” by ${author}` : `Searched “${title}”`;
}

/** Why each provider of `names` was not asked. */
export function missingKeyNotes(names: readonly string[]): string[] {
  return names.map((name) => {
    const setting = KEY_SETTINGS[name];
    const how = setting ? `set ${setting} in [online]` : "it needs an API key";
    return `${providerName(name)} was not asked: ${how}.`;
  });
}

/** One field of the metadata a match results in. */
export interface FieldRow {
  field: FieldName;
  label: string;
  value: string;
  /** Applying the match changes it. */
  changed: boolean;
  /** Locked: the match leaves it alone. */
  locked: boolean;
}

/** The fields of `metadata` with a value, in display order, then the synopsis
 * when it changes (too long to show here). */
export function resultRows(metadata: BookMetadata, changed: FieldSet, locked: FieldSet): FieldRow[] {
  const values: [FieldName, string, string | null][] = [
    ["title", "Title", metadata.title],
    ["authors", "Authors", metadata.authors.join(", ") || null],
    ["series", "Series", seriesLabel(metadata.series, metadata.series_index) || null],
    ["publisher", "Publisher", metadata.publisher],
    ["year", "Year", metadata.year === null ? null : String(metadata.year)],
    ["isbn", "ISBN", metadata.isbn],
    ["language", "Language", metadata.language],
    ["tags", "Tags", metadata.tags.join(", ") || null],
  ];
  const row = (field: FieldName, label: string, value: string): FieldRow => ({
    field,
    label,
    value,
    changed: changed.includes(field),
    locked: locked.includes(field),
  });
  const rows = values.flatMap(([field, label, value]) => (value?.trim() ? [row(field, label, value)] : []));
  if (changed.includes("synopsis")) {
    rows.push(row("synopsis", "Synopsis", "new"));
  }
  return rows;
}

/** Applying the match changes something (fields or an added cover). */
export function changesAnything(changed: FieldSet, cover: number | null): boolean {
  return changed.length > 0 || cover !== null;
}

/** The status line after a match was applied, and whether it is an error. */
export function appliedText(applied: MatchApplied): { text: string; error: boolean } {
  const count = applied.changed.length;
  const fields = `Metadata updated (${plural(count, "field")})`;
  if (applied.cover_error !== null) {
    const text =
      count === 0
        ? `Cannot add the cover: ${applied.cover_error}`
        : `${fields}; cannot add the cover: ${applied.cover_error}`;
    return { text, error: true };
  }
  if (applied.cover_added) {
    return { text: count === 0 ? "Cover added" : `${fields}, cover added`, error: false };
  }
  return { text: fields, error: false };
}

/** The summary of a fetch on many books, one part per outcome seen. */
export function fetchSummary(counts: FetchCounts): string[] {
  const parts = [`Updated ${plural(counts.updated.length, "book")}`];
  if (counts.covers > 0) {
    parts.push(`${plural(counts.covers, "cover")} added`);
  }
  if (counts.unchanged > 0) {
    parts.push(`${counts.unchanged} already up to date`);
  }
  if (counts.unsure > 0) {
    parts.push(`${counts.unsure} without a certain match (fetch each one to choose)`);
  }
  if (counts.failed > 0) {
    parts.push(`${counts.failed} failed (see the log)`);
  }
  return parts;
}

/** What a key press does in the candidate list. */
export type PickAction = { kind: "select"; index: number } | { kind: "apply" };

/** Arrows / Home / End move through `count` candidates, Enter applies. */
export function pickKey(key: string, index: number, count: number): PickAction | null {
  if (count === 0) {
    return null;
  }
  const last = count - 1;
  const targets: Record<string, number> = {
    ArrowUp: Math.max(index - 1, 0),
    ArrowDown: Math.min(index + 1, last),
    Home: 0,
    End: last,
  };
  const target = targets[key];
  if (target !== undefined) {
    return { kind: "select", index: target };
  }
  return key === "Enter" ? { kind: "apply" } : null;
}
