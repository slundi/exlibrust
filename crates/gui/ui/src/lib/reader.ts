// EPUB reader state helpers: display settings (from `[reader]`, changed in
// the reader and kept in localStorage), page turns across chapters, the link
// history, chapter titles and bookmark labels.
import type { Block, Chapter, Position, TocEntry } from "./api";

/** Pages (CSS columns) or one scrolling chapter. */
export type ReaderMode = "pages" | "scroll";

/** How chapters are shown. */
export interface ReaderSettings {
  /** Text size in pixels. */
  fontSize: number;
  /** Widest text column in characters, 0 for no limit. */
  width: number;
  /** Margin on each side in characters. */
  margin: number;
  mode: ReaderMode;
}

export const FONT_SIZES = { min: 12, max: 36, step: 2, initial: 18 };
export const WIDTHS = { min: 30, max: 200, step: 10 };
export const MARGINS = { min: 0, max: 12 };

const clamp = (value: number, min: number, max: number) => Math.min(Math.max(value, min), max);

/** The settings of `[reader]` (`max_width`, `margin`) before any change. */
export function defaultSettings(config: { max_width: number; margin: number }): ReaderSettings {
  return {
    fontSize: FONT_SIZES.initial,
    width: config.max_width === 0 ? 0 : clamp(config.max_width, WIDTHS.min, WIDTHS.max),
    margin: clamp(config.margin, MARGINS.min, MARGINS.max),
    mode: "pages",
  };
}

/** Stored settings over the defaults; unreadable or out-of-range values are ignored. */
export function readSettings(defaults: ReaderSettings, stored: string | null): ReaderSettings {
  if (!stored) {
    return defaults;
  }
  let value: unknown;
  try {
    value = JSON.parse(stored);
  } catch {
    return defaults;
  }
  if (typeof value !== "object" || value === null) {
    return defaults;
  }
  const record = value as Record<string, unknown>;
  const number = (key: string, min: number, max: number, fallback: number) => {
    const read = record[key];
    return typeof read === "number" && Number.isFinite(read) && read >= min && read <= max ? read : fallback;
  };
  const width = record.width === 0 ? 0 : number("width", WIDTHS.min, WIDTHS.max, defaults.width);
  return {
    fontSize: number("fontSize", FONT_SIZES.min, FONT_SIZES.max, defaults.fontSize),
    width,
    margin: number("margin", MARGINS.min, MARGINS.max, defaults.margin),
    mode: record.mode === "scroll" || record.mode === "pages" ? record.mode : defaults.mode,
  };
}

/** Text size changed by `steps` (bounded). */
export function changeFont(settings: ReaderSettings, steps: number): ReaderSettings {
  const fontSize = clamp(settings.fontSize + steps * FONT_SIZES.step, FONT_SIZES.min, FONT_SIZES.max);
  return { ...settings, fontSize };
}

/** Column width changed by `steps`; widening past the maximum removes the limit, narrowing it sets one. */
export function changeWidth(settings: ReaderSettings, steps: number): ReaderSettings {
  if (settings.width === 0) {
    return steps < 0 ? { ...settings, width: WIDTHS.max } : settings;
  }
  const width = settings.width + steps * WIDTHS.step;
  if (width > WIDTHS.max) {
    return { ...settings, width: 0 };
  }
  return { ...settings, width: clamp(width, WIDTHS.min, WIDTHS.max) };
}

/** Margins changed by `steps` characters (bounded). */
export function changeMargin(settings: ReaderSettings, steps: number): ReaderSettings {
  return { ...settings, margin: clamp(settings.margin + steps, MARGINS.min, MARGINS.max) };
}

/** Where to go in a chapter: a block, its start or its end. */
export type ChapterTarget = { block: number } | "start" | "end";

/** Where a page turn goes: another page of the chapter, another chapter, or nowhere. */
export type Turn =
  | { kind: "page"; page: number }
  | { kind: "chapter"; chapter: number; at: "start" | "end" }
  | null;

/** A turn by `step` pages from `page` of `pages`, in chapter `chapter` of `chapters`. */
export function turn(page: number, pages: number, chapter: number, chapters: number, step: number): Turn {
  const next = page + step;
  if (next >= 0 && next < pages) {
    return { kind: "page", page: next };
  }
  if (step > 0 && chapter + 1 < chapters) {
    return { kind: "chapter", chapter: chapter + 1, at: "start" };
  }
  if (step < 0 && chapter > 0) {
    return { kind: "chapter", chapter: chapter - 1, at: "end" };
  }
  return null;
}

/** Places left by following links, latest last (bounded). */
export const HISTORY_LIMIT = 50;

/** `history` with `position` added. */
export function pushHistory(history: readonly Position[], position: Position): Position[] {
  return [...history, position].slice(-HISTORY_LIMIT);
}

/** The title of chapter `index`: its table of contents entry, its own title, or its number. */
export function chapterTitle(chapters: readonly Chapter[], toc: readonly TocEntry[], index: number): string {
  const entry = toc.find((candidate) => candidate.chapter === index);
  return entry?.label || chapters[index]?.title || `Chapter ${index + 1}`;
}

/** The table of contents entry of the place read: the last one at or before it. */
export function currentEntry(toc: readonly TocEntry[], chapter: number): number {
  let current = -1;
  toc.forEach((entry, index) => {
    if (entry.chapter !== null && entry.chapter <= chapter) {
      if (current < 0 || (toc[current]?.chapter ?? -1) <= entry.chapter) {
        current = index;
      }
    }
  });
  return current;
}

/** Characters of a bookmark label taken from the text. */
export const LABEL_LENGTH = 60;

/** A bookmark label: the start of the block's text, or the chapter title. */
export function bookmarkLabel(block: Block | undefined, fallback: string): string {
  const text = (block?.content ?? [])
    .map((inline) => inline.text)
    .join("")
    .replace(/\s+/g, " ")
    .trim();
  if (!text) {
    return fallback;
  }
  const characters = Array.from(text);
  return characters.length > LABEL_LENGTH ? `${characters.slice(0, LABEL_LENGTH).join("").trimEnd()}…` : text;
}

/** The part of a chapter read, from the page shown or the scroll position. */
export function withinChapter(
  mode: ReaderMode,
  view: { page: number; pages: number; scrollTop: number; height: number; scrollHeight: number },
): number {
  if (mode === "pages") {
    return view.pages > 0 ? clamp((view.page + 1) / view.pages, 0, 1) : 0;
  }
  return view.scrollHeight > 0 ? clamp((view.scrollTop + view.height) / view.scrollHeight, 0, 1) : 0;
}
