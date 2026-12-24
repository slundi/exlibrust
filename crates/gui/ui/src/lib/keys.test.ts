import { describe, expect, it } from "vitest";

import { type KeyPress, type Layout, comicKey, libraryKey, readerKey } from "./keys";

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
    expect(libraryKey(press("m", { ctrlKey: true }), grid)).toEqual({ kind: "fetch" });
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

describe("reader keys", () => {
  it("turns pages and chapters", () => {
    expect(readerKey(press("ArrowRight"), "pages")).toEqual({ kind: "turn", step: 1 });
    expect(readerKey(press("PageUp"), "scroll")).toEqual({ kind: "turn", step: -1 });
    expect(readerKey(press(" "), "pages")).toEqual({ kind: "turn", step: 1 });
    expect(readerKey(press(" ", { shiftKey: true }), "pages")).toEqual({ kind: "turn", step: -1 });
    expect(readerKey(press("ArrowDown"), "pages")).toEqual({ kind: "turn", step: 1 });
    expect(readerKey(press("ArrowUp"), "pages")).toEqual({ kind: "turn", step: -1 });
    expect(readerKey(press("ArrowDown"), "scroll")).toBeNull();
    expect(readerKey(press("ArrowUp"), "scroll")).toBeNull();
    expect(readerKey(press("PageDown", { ctrlKey: true }), "pages")).toEqual({ kind: "chapter", step: 1 });
    expect(readerKey(press("PageUp", { metaKey: true }), "pages")).toEqual({ kind: "chapter", step: -1 });
    expect(readerKey(press("Home"), "pages")).toEqual({ kind: "edge", at: "start" });
    expect(readerKey(press("End"), "scroll")).toEqual({ kind: "edge", at: "end" });
  });

  it("maps history, text size, panels and closing", () => {
    expect(readerKey(press("ArrowLeft", { altKey: true }), "pages")).toEqual({ kind: "back" });
    expect(readerKey(press("Backspace"), "pages")).toEqual({ kind: "back" });
    expect(readerKey(press("x", { altKey: true }), "pages")).toBeNull();
    expect(readerKey(press("=", { ctrlKey: true }), "pages")).toEqual({ kind: "font", steps: 1 });
    expect(readerKey(press("+", { ctrlKey: true }), "pages")).toEqual({ kind: "font", steps: 1 });
    expect(readerKey(press("-", { ctrlKey: true }), "pages")).toEqual({ kind: "font", steps: -1 });
    expect(readerKey(press("0", { ctrlKey: true }), "pages")).toEqual({ kind: "font", steps: 0 });
    expect(readerKey(press("f", { ctrlKey: true }), "pages")).toEqual({ kind: "panel", panel: "search" });
    expect(readerKey(press("/"), "pages")).toEqual({ kind: "panel", panel: "search" });
    expect(readerKey(press("B", { ctrlKey: true }), "pages")).toEqual({ kind: "panel", panel: "bookmarks" });
    expect(readerKey(press("t"), "pages")).toEqual({ kind: "panel", panel: "contents" });
    expect(readerKey(press("d", { ctrlKey: true }), "pages")).toEqual({ kind: "bookmark" });
    expect(readerKey(press("Escape"), "pages")).toEqual({ kind: "close" });
    expect(readerKey(press("q", { ctrlKey: true }), "pages")).toBeNull();
    expect(readerKey(press("q"), "pages")).toBeNull();
  });
});

describe("comic keys", () => {
  it("turns by the side pointed to, reversed in manga order", () => {
    expect(comicKey(press("ArrowRight"), false)).toEqual({ kind: "turn", step: 1 });
    expect(comicKey(press("ArrowRight"), true)).toEqual({ kind: "turn", step: -1 });
    expect(comicKey(press("ArrowLeft"), false)).toEqual({ kind: "turn", step: -1 });
    expect(comicKey(press("ArrowLeft"), true)).toEqual({ kind: "turn", step: 1 });
    expect(comicKey(press("PageDown"), true)).toEqual({ kind: "turn", step: 1 });
    expect(comicKey(press(" "), true)).toEqual({ kind: "turn", step: 1 });
    expect(comicKey(press(" ", { shiftKey: true }), false)).toEqual({ kind: "turn", step: -1 });
    expect(comicKey(press("Backspace"), false)).toEqual({ kind: "turn", step: -1 });
    expect(comicKey(press("PageUp"), false)).toEqual({ kind: "turn", step: -1 });
  });

  it("scrolls, jumps and changes the view", () => {
    expect(comicKey(press("ArrowDown"), false)).toEqual({ kind: "scroll", step: 1 });
    expect(comicKey(press("ArrowUp"), false)).toEqual({ kind: "scroll", step: -1 });
    expect(comicKey(press("Home"), false)).toEqual({ kind: "edge", at: "first" });
    expect(comicKey(press("End"), false)).toEqual({ kind: "edge", at: "last" });
    expect(comicKey(press("g", { ctrlKey: true }), false)).toEqual({ kind: "go_to" });
    expect(comicKey(press("F"), false)).toEqual({ kind: "fit" });
    expect(comicKey(press("+"), false)).toEqual({ kind: "zoom", steps: 1 });
    expect(comicKey(press("=", { ctrlKey: true }), false)).toEqual({ kind: "zoom", steps: 1 });
    expect(comicKey(press("-", { metaKey: true }), false)).toEqual({ kind: "zoom", steps: -1 });
    expect(comicKey(press("0"), false)).toEqual({ kind: "zoom", steps: 0 });
    expect(comicKey(press("d"), false)).toEqual({ kind: "double" });
    expect(comicKey(press("r"), false)).toEqual({ kind: "direction" });
    expect(comicKey(press("t"), false)).toEqual({ kind: "strip" });
    expect(comicKey(press("d", { ctrlKey: true }), false)).toEqual({ kind: "bookmark" });
    expect(comicKey(press("b", { ctrlKey: true }), false)).toEqual({ kind: "bookmarks" });
    expect(comicKey(press("Escape"), false)).toEqual({ kind: "close" });
  });

  it("leaves other keys alone", () => {
    expect(comicKey(press("x"), false)).toBeNull();
    expect(comicKey(press("x", { ctrlKey: true }), false)).toBeNull();
    expect(comicKey(press("ArrowRight", { altKey: true }), false)).toBeNull();
  });
});
