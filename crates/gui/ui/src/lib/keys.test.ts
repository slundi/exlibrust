import { describe, expect, it } from "vitest";

import { type KeyPress, type Layout, libraryKey } from "./keys";

const press = (key: string, modifiers: Partial<KeyPress> = {}): KeyPress => ({
  key,
  ctrlKey: false,
  metaKey: false,
  shiftKey: false,
  altKey: false,
  ...modifiers,
});
const grid: Layout = { count: 20, cursor: 5, columns: 4, pageRows: 2 };

describe("library keys", () => {
  it("moves by one, by a row and by a page in the grid", () => {
    expect(libraryKey(press("ArrowRight"), grid)).toEqual({ kind: "move", index: 6, extend: false });
    expect(libraryKey(press("ArrowLeft"), grid)).toEqual({ kind: "move", index: 4, extend: false });
    expect(libraryKey(press("ArrowDown"), grid)).toEqual({ kind: "move", index: 9, extend: false });
    expect(libraryKey(press("ArrowUp"), grid)).toEqual({ kind: "move", index: 1, extend: false });
    expect(libraryKey(press("PageDown"), grid)).toEqual({ kind: "move", index: 13, extend: false });
    expect(libraryKey(press("PageUp"), grid)).toEqual({ kind: "move", index: 0, extend: false });
    expect(libraryKey(press("End", { shiftKey: true }), grid)).toEqual({
      kind: "move",
      index: 19,
      extend: true,
    });
    expect(libraryKey(press("Home"), grid)).toEqual({ kind: "move", index: 0, extend: false });
  });

  it("starts at the first book without a cursor and ignores moves in an empty list", () => {
    const fresh = { ...grid, cursor: -1 };
    expect(libraryKey(press("ArrowDown"), fresh)).toEqual({ kind: "move", index: 0, extend: false });
    expect(libraryKey(press("ArrowDown"), { ...grid, count: 0, cursor: -1 })).toBeNull();
    expect(libraryKey(press("ArrowDown"), { ...grid, cursor: 18 })).toEqual({
      kind: "move",
      index: 19,
      extend: false,
    });
  });

  it("maps the commands, with Ctrl or Cmd", () => {
    expect(libraryKey(press("a", { ctrlKey: true }), grid)).toEqual({ kind: "select_all" });
    expect(libraryKey(press("A", { metaKey: true }), grid)).toEqual({ kind: "select_all" });
    expect(libraryKey(press("f", { ctrlKey: true }), grid)).toEqual({ kind: "search" });
    expect(libraryKey(press("/"), grid)).toEqual({ kind: "search" });
    expect(libraryKey(press("i", { ctrlKey: true }), grid)).toEqual({ kind: "import" });
    expect(libraryKey(press(" "), grid)).toEqual({ kind: "toggle" });
    expect(libraryKey(press("Escape"), grid)).toEqual({ kind: "clear" });
    expect(libraryKey(press("Enter"), grid)).toEqual({ kind: "open" });
    expect(libraryKey(press("F2"), grid)).toEqual({ kind: "edit" });
    expect(libraryKey(press("Delete"), grid)).toEqual({ kind: "remove" });
  });

  it("leaves other keys alone", () => {
    expect(libraryKey(press("x"), grid)).toBeNull();
    expect(libraryKey(press("z", { ctrlKey: true }), grid)).toBeNull();
    expect(libraryKey(press("ArrowDown", { altKey: true }), grid)).toBeNull();
  });
});
