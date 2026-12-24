// Comic reader helpers: display settings (double pages, fit, page strip;
// kept in localStorage), the size of a spread for a fit and a zoom, pages to
// prefetch, manga order, zoom around the centre, go to page.
import type { Spread } from "./api";

/** Whole page, page width or page height fills the view. */
export type Fit = "page" | "width" | "height";
export const FITS: Fit[] = ["page", "width", "height"];
export const FIT_NAMES: Record<Fit, string> = { page: "Fit page", width: "Fit width", height: "Fit height" };

/** How pages are shown. */
export interface ComicSettings {
  double: boolean;
  fit: Fit;
  /** The thumbnail strip is open. */
  strip: boolean;
}

export const DEFAULT_COMIC: ComicSettings = { double: false, fit: "page", strip: false };

/** Zoom in percent of the fitted size. */
export const ZOOM = { min: 100, max: 400, step: 25 };

/** Stored settings over the defaults; unreadable values are ignored. */
export function readComicSettings(stored: string | null): ComicSettings {
  let value: unknown = null;
  try {
    value = stored ? JSON.parse(stored) : null;
  } catch {
    value = null;
  }
  if (typeof value !== "object" || value === null) {
    return { ...DEFAULT_COMIC };
  }
  const record = value as Record<string, unknown>;
  return {
    double: typeof record.double === "boolean" ? record.double : DEFAULT_COMIC.double,
    fit: FITS.includes(record.fit as Fit) ? (record.fit as Fit) : DEFAULT_COMIC.fit,
    strip: typeof record.strip === "boolean" ? record.strip : DEFAULT_COMIC.strip,
  };
}

/** The fit after `fit` (page → width → height → page). */
export function nextFit(fit: Fit): Fit {
  return FITS[(FITS.indexOf(fit) + 1) % FITS.length] ?? "page";
}

/** `zoom` changed by `steps` (0 resets it), bounded. */
export function zoomBy(zoom: number, steps: number): number {
  if (steps === 0) {
    return ZOOM.min;
  }
  return Math.min(Math.max(zoom + steps * ZOOM.step, ZOOM.min), ZOOM.max);
}

/** A zoom set directly (pinch), bounded and rounded to a whole percent. */
export function clampZoom(zoom: number): number {
  return Number.isFinite(zoom) ? Math.round(Math.min(Math.max(zoom, ZOOM.min), ZOOM.max)) : ZOOM.min;
}

/** Aspect assumed for a page not loaded yet. */
const PORTRAIT = 2 / 3;

/** Shown size of a spread: every page scaled to one height, side by side. */
export interface SpreadSize {
  height: number;
  widths: number[];
}

/** The size of pages of natural `sizes` (width, height; `null`: unknown) in a `view` for `fit` and `zoom`. */
export function spreadSize(
  sizes: readonly ([number, number] | null)[],
  view: { width: number; height: number },
  fit: Fit,
  zoom: number,
): SpreadSize {
  const ratios = sizes.map((size) => (size && size[0] > 0 && size[1] > 0 ? size[0] / size[1] : PORTRAIT));
  const total = ratios.reduce((sum, ratio) => sum + ratio, 0) || PORTRAIT;
  const fitted =
    fit === "height" ? view.height : fit === "width" ? view.width / total : Math.min(view.height, view.width / total);
  const height = Math.max(fitted, 1) * (zoom / 100);
  return { height, widths: ratios.map((ratio) => ratio * height) };
}

/** Pages in display order: right to left in manga order. */
export function displayOrder(pages: readonly number[], rightToLeft: boolean): number[] {
  return rightToLeft ? [...pages].reverse() : [...pages];
}

/** Pages worth loading ahead: those of the next and previous spreads (two of each in double mode). */
export function neighbours(spread: Spread, double: boolean, pages: number): number[] {
  const around: number[] = [];
  const add = (page: number | null, count: number) => {
    for (let offset = 0; page !== null && offset < count; offset += 1) {
      around.push(page + offset);
    }
  };
  add(spread.next, double ? 2 : 1);
  add(spread.previous, double ? 2 : 1);
  return [...new Set(around)].filter((page) => page >= 0 && page < pages && !spread.pages.includes(page));
}

/** The part of the book read when `shown` pages are on screen. */
export function withinComic(shown: readonly number[], pages: number): number {
  return pages > 0 && shown.length > 0 ? Math.min((Math.max(...shown) + 1) / pages, 1) : 0;
}

/** The label of a page (bookmarks, page strip). */
export function pageLabel(page: number): string {
  return `Page ${page + 1}`;
}

/** The page index of a typed page number (1-based), `null` when not a page. */
export function parsePage(text: string, pages: number): number | null {
  const number = Number(text.trim());
  return Number.isInteger(number) && number >= 1 && number <= pages ? number - 1 : null;
}

/** Scroll offsets keeping the point at the centre of the view in place when the content grows or shrinks. */
export function scrollAfterZoom(
  scroll: { left: number; top: number },
  view: { width: number; height: number },
  before: { width: number; height: number },
  after: { width: number; height: number },
): { left: number; top: number } {
  const centre = (offset: number, size: number, content: number) => (content > 0 ? (offset + size / 2) / content : 0.5);
  const x = centre(scroll.left, view.width, before.width);
  const y = centre(scroll.top, view.height, before.height);
  return {
    left: Math.max(x * after.width - view.width / 2, 0),
    top: Math.max(y * after.height - view.height / 2, 0),
  };
}
