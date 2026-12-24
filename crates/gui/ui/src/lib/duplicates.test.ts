import { describe, expect, it } from "vitest";

import type { Book, DuplicateCopy, DuplicateGroup, MergePlan, QualityReason } from "./api";
import {
  MERGE_CHOICES,
  confidenceKind,
  confidenceName,
  copyFacts,
  forgetGroup,
  mergeFacts,
  mergeIds,
  pointsLabel,
  reasonText,
  relativePath,
  scanStage,
} from "./duplicates";

const book = (id: number, format: "epub" | "cbz" = "epub"): Book => ({
  id,
  metadata: {
    title: `Book ${id}`,
    authors: [],
    synopsis: null,
    isbn: null,
    language: null,
    publisher: null,
    series: null,
    series_index: null,
    tags: [],
    year: null,
  },
  media_kind: "book",
  files: [{ path: `/library/${id}.${format}`, format, size: 2048, hash: "h", missing: false, managed: true }],
  locked: [],
  has_cover: true,
  added_at: 0,
  updated_at: 0,
});

const copy = (id: number, pages: number | null = null): DuplicateCopy => ({
  book: book(id),
  pages,
  quality: { score: 1, reasons: [] },
});

const group = (...ids: number[]): DuplicateGroup => ({
  confidence: "same_isbn",
  copies: ids.map((id) => copy(id)),
  similarity: null,
  points: ids.map(() => []),
});

const PLAN: MergePlan = {
  keep: 1,
  removed: [2],
  metadata: book(1).metadata,
  filled: [],
  progress_from: null,
  bookmarks: 0,
  devices: [],
  cover_from: null,
  attached: [],
  deleted: [],
  renamed: [],
};

describe("confidence", () => {
  it("names each confidence, with the similarity of same content", () => {
    expect(confidenceName({ confidence: "exact_copy", similarity: null })).toBe("Exact copies (same file)");
    expect(confidenceName({ confidence: "same_content", similarity: 0.874 })).toBe("Same content (87 % in common)");
    expect(confidenceName({ confidence: "same_content", similarity: null })).toBe("Same content");
    expect(confidenceName({ confidence: "doubtful", similarity: null })).toContain("Doubtful");
    expect(confidenceKind("exact_copy")).toBe("success");
    expect(confidenceKind("same_metadata")).toBe("accent");
    expect(confidenceKind("doubtful")).toBe("warning");
  });
});

describe("reasonText", () => {
  it("describes every reason as the TUI does", () => {
    const reasons: [QualityReason, string][] = [
      [{ reason: "metadata", filled: 5, locked: 2 }, "5 of 9 metadata fields, 2 edited"],
      [{ reason: "cover", width: 600, height: 900 }, "cover 600×900"],
      [{ reason: "no_cover" }, "no cover"],
      [{ reason: "page_resolution", width: 1200, height: 1800 }, "pages 1200×1800"],
      [{ reason: "format", format: "epub", epub_version: 3 }, "EPUB 3"],
      [{ reason: "format", format: "cbr", epub_version: null }, "CBR"],
      [{ reason: "table_of_contents", entries: 0 }, "no table of contents"],
      [{ reason: "table_of_contents", entries: 1 }, "table of contents (1 entry)"],
      [{ reason: "broken_chapters", broken: 2, total: 10 }, "2 of 10 chapters broken"],
      [{ reason: "missing_file" }, "file missing"],
      [{ reason: "unreadable", message: "bad zip" }, "unreadable: bad zip"],
      [{ reason: "reading_progress", fraction: 0.456 }, "read 46 %"],
      [{ reason: "bookmarks", count: 2 }, "2 bookmarks"],
    ];
    for (const [reason, text] of reasons) {
      expect(reasonText(reason)).toBe(text);
    }
  });

  it("signs the points", () => {
    expect(pointsLabel(4)).toEqual({ text: "+4", kind: "success" });
    expect(pointsLabel(-5)).toEqual({ text: "-5", kind: "error" });
    expect(pointsLabel(0)).toEqual({ text: "0", kind: "muted" });
  });
});

describe("copies", () => {
  it("lists the facts of a copy", () => {
    expect(copyFacts(copy(3))).toEqual(["book 3", "epub", "2.0 KB"]);
    expect(copyFacts(copy(4, 1))).toEqual(["book 4", "epub", "2.0 KB", "1 page"]);
  });

  it("shows paths inside the library relative to it", () => {
    expect(relativePath("/library/a/b.epub", "/library")).toBe("a/b.epub");
    expect(relativePath("/library/a/b.epub", "/library/")).toBe("a/b.epub");
    expect(relativePath("/elsewhere/b.epub", "/library")).toBe("/elsewhere/b.epub");
    expect(relativePath("/library2/b.epub", "/library")).toBe("/library2/b.epub");
  });

  it("merges the others into the chosen copy", () => {
    expect(mergeIds(group(1, 2, 3), 1)).toEqual({ keep: 2, others: [1, 3] });
    expect(mergeIds(group(1, 2), 5)).toBeNull();
  });

  it("forgets the group of a book", () => {
    expect(forgetGroup([group(1, 2), group(3, 4)], 4)).toEqual([group(1, 2)]);
  });
});

describe("merge", () => {
  it("offers the safest choice first", () => {
    expect(MERGE_CHOICES.map((choice) => choice.key)).toEqual(["keep", "delete", "attach"]);
    expect(MERGE_CHOICES[0]?.action).toEqual({ remove: "keep" });
  });

  it("lists what a merge carries over", () => {
    expect(mergeFacts(PLAN)).toEqual(["Nothing to carry over: the others are only removed"]);
    const busy: MergePlan = {
      ...PLAN,
      filled: ["year", "title"],
      progress_from: 2,
      bookmarks: 1,
      cover_from: 2,
      devices: ["kobo:KOBOeReader"],
      attached: ["/library/2.cbz"],
      deleted: ["/library/3.epub", "/library/4.epub"],
      renamed: [{ book: 1, from: "a", to: "b" }],
    };
    expect(mergeFacts(busy)).toEqual([
      "Filled from the others: title, year",
      "Reading position from book 2",
      "1 bookmark moved over",
      "Cover from book 2",
      "E-reader copies on kobo:KOBOeReader",
      "1 file attached as other formats",
      "2 files deleted from the disk",
      "1 file renamed after the pattern",
    ]);
  });
});

describe("scanStage", () => {
  it("describes both stages", () => {
    expect(scanStage({ stage: "signatures", done: 0, total: 0 })).toEqual({ text: "Scanning…", share: null });
    expect(scanStage({ stage: "signatures", done: 2, total: 8 })).toEqual({ text: "Reading 2 / 8", share: 0.25 });
    expect(scanStage({ stage: "rating", done: 1, total: 2 })).toEqual({ text: "Rating copies 1 / 2", share: 0.5 });
  });
});
