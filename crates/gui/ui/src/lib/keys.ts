// Keyboard navigation of the library: desktop conventions (fixed, unlike the
// TUI's `[keys.*]`). Arrows / Home / End / PageUp / PageDown move the cursor,
// Shift extends the selection, Space toggles, Ctrl+A selects all shown,
// Ctrl+M fetches metadata online.

/** The parts of a `KeyboardEvent` the library looks at. */
export interface KeyPress {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
}

/** Where the cursor is and how the books are laid out. */
export interface Layout {
  /** Books shown. */
  count: number;
  /** Position of the cursor, -1 without one. */
  cursor: number;
  /** Books per row: 1 in the table. */
  columns: number;
  /** Whole rows in view (a page). */
  pageRows: number;
}

/** What a key press asks for. */
export type KeyAction =
  | { kind: "move"; index: number; extend: boolean }
  | { kind: "toggle" }
  | { kind: "select_all" }
  | { kind: "clear" }
  | { kind: "open" }
  | { kind: "edit" }
  | { kind: "remove" }
  | { kind: "search" }
  | { kind: "import" }
  | { kind: "fetch" };

/** The cursor moved by `step` books, kept in the list. */
function moved(layout: Layout, step: number): number {
  if (layout.cursor < 0) {
    return 0;
  }
  return Math.min(Math.max(layout.cursor + step, 0), layout.count - 1);
}

/** The action of a key press in the grid or the table, `null` for others. */
export function libraryKey(press: KeyPress, layout: Layout): KeyAction | null {
  const command = press.ctrlKey || press.metaKey;
  if (press.altKey) {
    return null;
  }
  if (command) {
    switch (press.key.toLowerCase()) {
      case "a":
        return { kind: "select_all" };
      case "f":
        return { kind: "search" };
      case "i":
        return { kind: "import" };
      case "m":
        return { kind: "fetch" };
      default:
        return null;
    }
  }
  const page = layout.columns * layout.pageRows;
  const steps: Record<string, number> = {
    ArrowLeft: -1,
    ArrowRight: 1,
    ArrowUp: -layout.columns,
    ArrowDown: layout.columns,
    PageUp: -page,
    PageDown: page,
  };
  const step = steps[press.key];
  if (step !== undefined || press.key === "Home" || press.key === "End") {
    if (layout.count === 0) {
      return null;
    }
    const index =
      press.key === "Home" ? 0 : press.key === "End" ? layout.count - 1 : moved(layout, step ?? 0);
    return { kind: "move", index, extend: press.shiftKey };
  }
  switch (press.key) {
    case " ":
      return { kind: "toggle" };
    case "Escape":
      return { kind: "clear" };
    case "Enter":
      return { kind: "open" };
    case "F2":
      return { kind: "edit" };
    case "Delete":
      return { kind: "remove" };
    case "/":
      return { kind: "search" };
    default:
      return null;
  }
}

/** What a key press asks the EPUB reader for. */
export type ReaderAction =
  | { kind: "turn"; step: 1 | -1 }
  | { kind: "chapter"; step: 1 | -1 }
  | { kind: "edge"; at: "start" | "end" }
  | { kind: "back" }
  | { kind: "font"; steps: number }
  | { kind: "panel"; panel: "contents" | "search" | "bookmarks" | "display" }
  | { kind: "bookmark" }
  | { kind: "close" };

/**
 * The reader's action of a key press, `null` for keys it leaves alone (Up /
 * Down scroll natively in scroll mode). Pages: Right / Left, PageDown /
 * PageUp, Space / Shift+Space (a screen in scroll mode); Ctrl+PageDown /
 * PageUp chapters; Home / End the chapter's start or end; Alt+Left or
 * Backspace back after a link; Ctrl + / - / 0 text size; Ctrl+F or `/`
 * search; Ctrl+B bookmarks, Ctrl+D adds one; T contents; Escape closes.
 */
export function readerKey(press: KeyPress, mode: "pages" | "scroll"): ReaderAction | null {
  const command = press.ctrlKey || press.metaKey;
  if (press.altKey) {
    return press.key === "ArrowLeft" && !command ? { kind: "back" } : null;
  }
  if (command) {
    switch (press.key) {
      case "PageDown":
        return { kind: "chapter", step: 1 };
      case "PageUp":
        return { kind: "chapter", step: -1 };
      case "+":
      case "=":
        return { kind: "font", steps: 1 };
      case "-":
        return { kind: "font", steps: -1 };
      case "0":
        return { kind: "font", steps: 0 };
      default:
        break;
    }
    switch (press.key.toLowerCase()) {
      case "f":
        return { kind: "panel", panel: "search" };
      case "b":
        return { kind: "panel", panel: "bookmarks" };
      case "d":
        return { kind: "bookmark" };
      default:
        return null;
    }
  }
  switch (press.key) {
    case "ArrowRight":
    case "PageDown":
      return { kind: "turn", step: 1 };
    case "ArrowLeft":
    case "PageUp":
      return { kind: "turn", step: -1 };
    case "ArrowDown":
      return mode === "pages" ? { kind: "turn", step: 1 } : null;
    case "ArrowUp":
      return mode === "pages" ? { kind: "turn", step: -1 } : null;
    case " ":
      return { kind: "turn", step: press.shiftKey ? -1 : 1 };
    case "Home":
      return { kind: "edge", at: "start" };
    case "End":
      return { kind: "edge", at: "end" };
    case "Backspace":
      return { kind: "back" };
    case "/":
      return { kind: "panel", panel: "search" };
    case "t":
    case "T":
      return { kind: "panel", panel: "contents" };
    case "Escape":
      return { kind: "close" };
    default:
      return null;
  }
}

/** What a key press asks the comic reader for. */
export type ComicAction =
  | { kind: "turn"; step: 1 | -1 }
  | { kind: "scroll"; step: 1 | -1 }
  | { kind: "edge"; at: "first" | "last" }
  | { kind: "go_to" }
  | { kind: "fit" }
  | { kind: "zoom"; steps: number }
  | { kind: "double" }
  | { kind: "direction" }
  | { kind: "strip" }
  | { kind: "bookmark" }
  | { kind: "bookmarks" }
  | { kind: "close" };

/**
 * The comic reader's action of a key press, as the TUI's comic keys:
 * Right / Left turn by the side they point to (the page on the left comes
 * next in manga order), Space / PageDown next, Shift+Space / PageUp /
 * Backspace previous, Down / Up scroll (turning at the edge), Home / End,
 * Ctrl+G go to page, F fit, + / - / 0 zoom (with or without Ctrl), D double
 * pages, R direction, T page strip, Ctrl+D bookmark, Ctrl+B bookmarks,
 * Escape closes.
 */
export function comicKey(press: KeyPress, rightToLeft: boolean): ComicAction | null {
  if (press.altKey) {
    return null;
  }
  const command = press.ctrlKey || press.metaKey;
  switch (press.key) {
    case "+":
    case "=":
      return { kind: "zoom", steps: 1 };
    case "-":
      return { kind: "zoom", steps: -1 };
    case "0":
      return { kind: "zoom", steps: 0 };
    default:
      break;
  }
  if (command) {
    switch (press.key.toLowerCase()) {
      case "g":
        return { kind: "go_to" };
      case "d":
        return { kind: "bookmark" };
      case "b":
        return { kind: "bookmarks" };
      default:
        return null;
    }
  }
  switch (press.key) {
    case "ArrowRight":
      return { kind: "turn", step: rightToLeft ? -1 : 1 };
    case "ArrowLeft":
      return { kind: "turn", step: rightToLeft ? 1 : -1 };
    case "PageDown":
      return { kind: "turn", step: 1 };
    case "PageUp":
    case "Backspace":
      return { kind: "turn", step: -1 };
    case " ":
      return { kind: "turn", step: press.shiftKey ? -1 : 1 };
    case "ArrowDown":
      return { kind: "scroll", step: 1 };
    case "ArrowUp":
      return { kind: "scroll", step: -1 };
    case "Home":
      return { kind: "edge", at: "first" };
    case "End":
      return { kind: "edge", at: "last" };
    case "Escape":
      return { kind: "close" };
    default:
      break;
  }
  switch (press.key.toLowerCase()) {
    case "f":
      return { kind: "fit" };
    case "d":
      return { kind: "double" };
    case "r":
      return { kind: "direction" };
    case "t":
      return { kind: "strip" };
    default:
      return null;
  }
}
