import { describe, expect, it } from "vitest";

import {
  EMPTY,
  click,
  cursorIndex,
  inOrder,
  moveTo,
  retain,
  selectAll,
  single,
  toggleCursor,
} from "./selection";

const ids = [10, 11, 12, 13, 14];
const plain = { toggle: false, range: false };
const toggle = { toggle: true, range: false };
const range = { toggle: false, range: true };

describe("selection", () => {
  it("selects one book on a plain click", () => {
    const selection = click(EMPTY, ids, 2, plain);
    expect([...selection.selected]).toEqual([12]);
    expect(selection.anchor).toBe(12);
    expect(single(selection)).toBe(12);
    expect(click(selection, ids, 1, plain).selected).toEqual(new Set([11]));
  });

  it("toggles with Ctrl and ranges with Shift from the anchor", () => {
    let selection = click(EMPTY, ids, 1, plain);
    selection = click(selection, ids, 3, toggle);
    expect(selection.selected).toEqual(new Set([11, 13]));
    expect(single(selection)).toBeNull();
    selection = click(selection, ids, 3, toggle);
    expect(selection.selected).toEqual(new Set([11]));

    selection = click(EMPTY, ids, 3, plain);
    selection = click(selection, ids, 1, range);
    expect(inOrder(selection, ids)).toEqual([11, 12, 13]);
    // The anchor stays: a second Shift-click replaces the range.
    selection = click(selection, ids, 4, range);
    expect(inOrder(selection, ids)).toEqual([13, 14]);
    // Ctrl-Shift adds the range to what is selected.
    selection = click(click(EMPTY, ids, 0, plain), ids, 2, toggle);
    selection = click(selection, ids, 4, { toggle: true, range: true });
    expect(inOrder(selection, ids)).toEqual([10, 12, 13, 14]);
  });

  it("moves with the keyboard, extending with Shift, clamped", () => {
    let selection = moveTo(EMPTY, ids, 0, false);
    selection = moveTo(selection, ids, 2, true);
    expect(inOrder(selection, ids)).toEqual([10, 11, 12]);
    expect(cursorIndex(selection, ids)).toBe(2);
    selection = moveTo(selection, ids, 99, false);
    expect(inOrder(selection, ids)).toEqual([14]);
    expect(moveTo(EMPTY, [], 0, false)).toBe(EMPTY);
  });

  it("toggles the cursor, selects all and keeps what is still shown", () => {
    let selection = toggleCursor(moveTo(EMPTY, ids, 1, false), ids);
    expect(selection.selected.size).toBe(0);
    expect(toggleCursor(EMPTY, ids)).toBe(EMPTY);
    selection = selectAll(selection, ids);
    expect(selection.selected.size).toBe(5);
    expect(selection.cursor).toBe(11);
    selection = retain(selection, [11, 14]);
    expect(inOrder(selection, [11, 14])).toEqual([11, 14]);
    expect(retain(selection, [14]).cursor).toBeNull();
    expect(selectAll(EMPTY, ids).cursor).toBe(10);
  });

  it("ignores clicks outside the list", () => {
    expect(click(EMPTY, ids, 9, plain)).toBe(EMPTY);
  });
});
