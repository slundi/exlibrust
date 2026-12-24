import { describe, expect, it } from "vitest";

import type { Block, Chapter, TocEntry } from "./api";
import {
  HISTORY_LIMIT,
  LABEL_LENGTH,
  bookmarkLabel,
  changeFont,
  changeMargin,
  changeWidth,
  chapterTitle,
  currentEntry,
  defaultSettings,
  pushHistory,
  readSettings,
  turn,
  withinChapter,
} from "./reader";

const defaults = defaultSettings({ max_width: 80, margin: 2 });

describe("reader settings", () => {
  it("starts from [reader]", () => {
    expect(defaults).toEqual({ fontSize: 18, width: 80, margin: 2, mode: "pages" });
    expect(defaultSettings({ max_width: 0, margin: 99 })).toMatchObject({ width: 0, margin: 12 });
    expect(defaultSettings({ max_width: 5, margin: 0 }).width).toBe(30);
  });

  it("reads stored settings and ignores bad values", () => {
    expect(readSettings(defaults, null)).toBe(defaults);
    expect(readSettings(defaults, "not json")).toBe(defaults);
    expect(readSettings(defaults, "3")).toBe(defaults);
    expect(readSettings(defaults, JSON.stringify({ fontSize: 24, width: 0, margin: 4, mode: "scroll" }))).toEqual({
      fontSize: 24,
      width: 0,
      margin: 4,
      mode: "scroll",
    });
    expect(readSettings(defaults, JSON.stringify({ fontSize: 999, width: "x", mode: "other" }))).toEqual(defaults);
  });

  it("changes the font, width and margins within bounds", () => {
    expect(changeFont(defaults, 1).fontSize).toBe(20);
    expect(changeFont(defaults, -99).fontSize).toBe(12);
    expect(changeWidth(defaults, 1).width).toBe(90);
    expect(changeWidth(defaults, -99).width).toBe(30);
    expect(changeWidth({ ...defaults, width: 200 }, 1).width).toBe(0);
    expect(changeWidth({ ...defaults, width: 0 }, 1).width).toBe(0);
    expect(changeWidth({ ...defaults, width: 0 }, -1).width).toBe(200);
    expect(changeMargin(defaults, 3).margin).toBe(5);
    expect(changeMargin(defaults, -9).margin).toBe(0);
  });
});

describe("page turns", () => {
  it("turns pages, then chapters, and stops at the ends", () => {
    expect(turn(0, 3, 0, 2, 1)).toEqual({ kind: "page", page: 1 });
    expect(turn(2, 3, 0, 2, 1)).toEqual({ kind: "chapter", chapter: 1, at: "start" });
    expect(turn(0, 3, 1, 2, -1)).toEqual({ kind: "chapter", chapter: 0, at: "end" });
    expect(turn(2, 3, 1, 2, 1)).toBeNull();
    expect(turn(0, 3, 0, 2, -1)).toBeNull();
  });

  it("keeps a bounded link history", () => {
    let history = pushHistory([], { chapter: 0, offset: 1 });
    expect(history).toEqual([{ chapter: 0, offset: 1 }]);
    for (let index = 0; index < HISTORY_LIMIT + 5; index += 1) {
      history = pushHistory(history, { chapter: index, offset: 0 });
    }
    expect(history.length).toBe(HISTORY_LIMIT);
    expect(history.at(-1)?.chapter).toBe(HISTORY_LIMIT + 4);
  });

  it("measures the part of a chapter read", () => {
    const view = { page: 1, pages: 4, scrollTop: 0, height: 0, scrollHeight: 0 };
    expect(withinChapter("pages", view)).toBe(0.5);
    expect(withinChapter("pages", { ...view, pages: 0 })).toBe(0);
    expect(withinChapter("scroll", { ...view, scrollTop: 100, height: 100, scrollHeight: 400 })).toBe(0.5);
    expect(withinChapter("scroll", view)).toBe(0);
  });
});

describe("labels", () => {
  const chapters: Chapter[] = [
    { href: "/a.xhtml", title: "Own title", size: 10 },
    { href: "/b.xhtml", title: null, size: 10 },
    { href: "/c.xhtml", title: null, size: 10 },
  ];
  const toc: TocEntry[] = [
    { label: "Part one", depth: 0, chapter: null, fragment: null },
    { label: "Arrakis", depth: 1, chapter: 1, fragment: null },
    { label: "Spice", depth: 2, chapter: 1, fragment: "spice" },
    { label: "Caladan", depth: 1, chapter: 2, fragment: null },
  ];

  it("names chapters", () => {
    expect(chapterTitle(chapters, toc, 0)).toBe("Own title");
    expect(chapterTitle(chapters, toc, 1)).toBe("Arrakis");
    expect(chapterTitle(chapters, [], 2)).toBe("Chapter 3");
  });

  it("finds the table of contents entry of a chapter", () => {
    expect(currentEntry(toc, 0)).toBe(-1);
    expect(currentEntry(toc, 1)).toBe(2);
    expect(currentEntry(toc, 2)).toBe(3);
  });

  it("labels bookmarks from the text", () => {
    const block = (text: string): Block => ({
      kind: "paragraph",
      content: [{ text, style: { bold: false, italic: false, code: false, strike: false, underline: false, superscript: false, subscript: false }, link: null }],
      list_depth: 0,
      quote_depth: 0,
    });
    expect(bookmarkLabel(block("  The spice\n must flow. "), "Arrakis")).toBe("The spice must flow.");
    expect(bookmarkLabel(block(" "), "Arrakis")).toBe("Arrakis");
    expect(bookmarkLabel(undefined, "Arrakis")).toBe("Arrakis");
    const long = bookmarkLabel(block("é".repeat(100)), "x");
    expect(Array.from(long).length).toBe(LABEL_LENGTH + 1);
  });
});
