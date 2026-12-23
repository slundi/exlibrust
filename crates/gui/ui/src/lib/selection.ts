// Selection of books in the grid and the table: click, Ctrl/Cmd-click
// (toggle), Shift-click (range from the anchor), keyboard moves, select all.
// Immutable values keyed by book id, so a reload or a search keeps what is
// still shown.
import type { BookId } from "./api";

export interface Selection {
  /** Selected books. */
  readonly selected: ReadonlySet<BookId>;
  /** Start of Shift ranges. */
  readonly anchor: BookId | null;
  /** Book with the keyboard focus. */
  readonly cursor: BookId | null;
}

/** Modifier keys of a click or a key press. */
export interface Modifiers {
  /** Ctrl (Cmd on macOS): toggle one book. */
  toggle: boolean;
  /** Shift: select a range from the anchor. */
  range: boolean;
}

export const EMPTY: Selection = { selected: new Set(), anchor: null, cursor: null };

/** The ids between positions `from` and `to` of `ids`, both included. */
function span(ids: readonly BookId[], from: number, to: number): BookId[] {
  const [start, end] = from <= to ? [from, to] : [to, from];
  return ids.slice(start, end + 1);
}

/** A click on the book at `index` of `ids` (the books shown, in order). */
export function click(
  selection: Selection,
  ids: readonly BookId[],
  index: number,
  modifiers: Modifiers,
): Selection {
  const id = ids[index];
  if (id === undefined) {
    return selection;
  }
  if (modifiers.range) {
    const anchorIndex = selection.anchor === null ? -1 : ids.indexOf(selection.anchor);
    const from = anchorIndex < 0 ? index : anchorIndex;
    const range = span(ids, from, index);
    const selected = modifiers.toggle ? new Set([...selection.selected, ...range]) : new Set(range);
    return { selected, anchor: ids[from] ?? id, cursor: id };
  }
  if (modifiers.toggle) {
    const selected = new Set(selection.selected);
    if (selected.has(id)) {
      selected.delete(id);
    } else {
      selected.add(id);
    }
    return { selected, anchor: id, cursor: id };
  }
  return { selected: new Set([id]), anchor: id, cursor: id };
}

/** The keyboard moved to `index`: select it alone, or extend the range. */
export function moveTo(
  selection: Selection,
  ids: readonly BookId[],
  index: number,
  extend: boolean,
): Selection {
  const clamped = Math.min(Math.max(index, 0), ids.length - 1);
  return click(selection, ids, clamped, { toggle: false, range: extend });
}

/** Space: toggles the book under the cursor. */
export function toggleCursor(selection: Selection, ids: readonly BookId[]): Selection {
  const index = cursorIndex(selection, ids);
  return index < 0 ? selection : click(selection, ids, index, { toggle: true, range: false });
}

/** Every book shown. */
export function selectAll(selection: Selection, ids: readonly BookId[]): Selection {
  const cursor = selection.cursor !== null && ids.includes(selection.cursor) ? selection.cursor : (ids[0] ?? null);
  return { selected: new Set(ids), anchor: cursor, cursor };
}

/** Drops the books that are no longer shown. */
export function retain(selection: Selection, ids: readonly BookId[]): Selection {
  const shown = new Set(ids);
  const keep = (id: BookId | null) => (id !== null && shown.has(id) ? id : null);
  return {
    selected: new Set([...selection.selected].filter((id) => shown.has(id))),
    anchor: keep(selection.anchor),
    cursor: keep(selection.cursor),
  };
}

/** The selected books in the order shown (the renumbering order of bulk edits). */
export function inOrder(selection: Selection, ids: readonly BookId[]): BookId[] {
  return ids.filter((id) => selection.selected.has(id));
}

/** Position of the cursor in `ids`, -1 without one. */
export function cursorIndex(selection: Selection, ids: readonly BookId[]): number {
  return selection.cursor === null ? -1 : ids.indexOf(selection.cursor);
}

/** The one selected book, `null` when none or several are. */
export function single(selection: Selection): BookId | null {
  if (selection.selected.size !== 1) {
    return null;
  }
  const [id] = selection.selected;
  return id ?? null;
}
