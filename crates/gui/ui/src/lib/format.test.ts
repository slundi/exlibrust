import { describe, expect, it } from "vitest";

import {
  authorsLabel,
  errorMessage,
  formatDate,
  formatNumber,
  formatSize,
  plural,
  seriesLabel,
  titleOf,
} from "./format";

describe("format", () => {
  it("formats sizes", () => {
    expect(formatSize(512)).toBe("512 B");
    expect(formatSize(1536)).toBe("1.5 KB");
    expect(formatSize(20 * 1024 * 1024)).toBe("20 MB");
    expect(formatSize(1024 ** 5)).toBe("1024 TB");
  });

  it("formats dates in the given locale", () => {
    expect(formatDate(0, "en-GB", "UTC")).toBe("1 Jan 1970");
  });

  it("formats series, numbers and authors", () => {
    expect(formatNumber(2)).toBe("2");
    expect(formatNumber(2.5)).toBe("2.5");
    expect(formatNumber(1 / 3)).toBe("0.33");
    expect(seriesLabel("Dune", 2)).toBe("Dune #2");
    expect(seriesLabel("Dune", null)).toBe("Dune");
    expect(seriesLabel(null, 2)).toBe("");
    expect(authorsLabel(["Frank Herbert", "Brian Herbert"])).toBe("Frank Herbert, Brian Herbert");
    expect(titleOf({ title: "  " })).toBe("Untitled");
    expect(titleOf({ title: "Dune" })).toBe("Dune");
    expect(plural(1, "book")).toBe("1 book");
    expect(plural(3, "book")).toBe("3 books");
  });

  it("reads command errors and thrown values", () => {
    expect(errorMessage({ kind: "invalid", message: "Year: bad" })).toBe("Year: bad");
    expect(errorMessage(new Error("boom"))).toBe("boom");
    expect(errorMessage("plain")).toBe("plain");
  });
});
