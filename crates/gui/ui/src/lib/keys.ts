// Keyboard navigation of the library: desktop conventions (fixed, unlike the
// TUI's `[keys.*]`). Arrows / Home / End / PageUp / PageDown move the cursor,
// Shift extends the selection, Space toggles, Ctrl+A selects all shown.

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
  | { kind: "import" };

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
