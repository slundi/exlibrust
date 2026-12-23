// Display text of book values: sizes, dates, series, authors.
import type { BookSummary, CommandError } from "./api";

const UNITS = ["B", "KB", "MB", "GB", "TB"];

/** A byte count in the largest unit below 1,024 ("1.5 MB"). */
export function formatSize(bytes: number): string {
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = unit === 0 || value >= 10 ? 0 : 1;
  return `${value.toFixed(digits)} ${UNITS[unit]}`;
}

/** A Unix time (seconds) as a date of the user's locale. */
export function formatDate(seconds: number, locale?: string, timeZone?: string): string {
  return new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeZone }).format(
    new Date(seconds * 1000),
  );
}

/** A series number without trailing zeros ("2", "2.5"). */
export function formatNumber(index: number): string {
  return Number.isInteger(index) ? String(index) : String(Number(index.toFixed(2)));
}

/** "Series #2", the series alone, or "" without a series. */
export function seriesLabel(series: string | null, index: number | null): string {
  if (!series) {
    return "";
  }
  return index === null ? series : `${series} #${formatNumber(index)}`;
}

/** Authors joined for display. */
export function authorsLabel(authors: readonly string[]): string {
  return authors.join(", ");
}

/** The title shown for a book (catalogued books may have none). */
export function titleOf(book: Pick<BookSummary, "title">): string {
  return book.title?.trim() || "Untitled";
}

/** The message of a rejected command or a thrown error. */
export function errorMessage(error: unknown): string {
  if (typeof error === "object" && error !== null && "message" in error) {
    return String((error as CommandError).message);
  }
  return String(error);
}

/** "1 book", "3 books". */
export function plural(count: number, word: string): string {
  return `${count} ${word}${count === 1 ? "" : "s"}`;
}
