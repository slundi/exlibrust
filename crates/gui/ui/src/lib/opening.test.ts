import { describe, expect, it } from "vitest";

import type { LibraryInfo } from "./api";
import { planOpening, reloadedText } from "./opening";

describe("planOpening", () => {
  it("reads the first catalogued file and imports the others", () => {
    const book = (id: number) => ({ id, format: "epub" as const, title: null });
    expect(
      planOpening([
        { path: "/a.epub", book: null },
        { path: "/b.epub", book: book(2) },
        { path: "/c.epub", book: book(3) },
        { path: "/d.cbz", book: undefined },
      ]),
    ).toEqual({ read: { id: 2, format: "epub" }, imports: ["/a.epub", "/d.cbz"] });
    expect(planOpening([])).toEqual({ read: null, imports: [] });
  });
});

describe("reloadedText", () => {
  const info = {} as LibraryInfo;

  it("names the sections that wait for a restart", () => {
    expect(reloadedText({ info, restart: [] })).toBe("Settings reloaded.");
    expect(reloadedText({ info, restart: ["import", "online"] })).toBe(
      "Settings reloaded; restart exlibrust to apply [import], [online].",
    );
  });
});
