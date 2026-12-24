import { describe, expect, it } from "vitest";

import type { Inline } from "./api";
import { splitInlines } from "./highlight";

const inline = (text: string): Inline => ({
  text,
  style: { bold: false, italic: false, code: false, strike: false, underline: false, superscript: false, subscript: false },
  link: null,
});

describe("highlight", () => {
  it("marks ranges inside and across inlines", () => {
    const parts = splitInlines([inline("The spice "), inline("must flow")], [{ start: 4, end: 9 }, { start: 8, end: 14 }]);
    expect(parts).toEqual([
      [
        { text: "The ", marked: false },
        { text: "spice", marked: true },
        { text: " ", marked: true },
      ],
      [
        { text: "must", marked: true },
        { text: " flow", marked: false },
      ],
    ]);
  });

  it("counts code points, not UTF-16 units", () => {
    const parts = splitInlines([inline("😀 café")], [{ start: 2, end: 6 }]);
    expect(parts[0]).toEqual([
      { text: "😀 ", marked: false },
      { text: "café", marked: true },
    ]);
  });

  it("leaves text without matches whole", () => {
    expect(splitInlines([inline("abc"), inline("")], [])).toEqual([[{ text: "abc", marked: false }], []]);
  });
});
