import { describe, expect, it } from "vitest";

import type { MetadataText } from "./api";
import {
  bulkInitial,
  bulkIsEmpty,
  bulkText,
  changedFields,
  errorsByField,
  locksAfterSave,
} from "./forms";

const original: MetadataText = {
  title: "Dune",
  authors: "Frank Herbert",
  series: "Dune",
  number: "1",
  language: "en",
  publisher: "",
  year: "1965",
  isbn: "",
  tags: "sf",
  synopsis: "",
};

describe("edit form", () => {
  it("finds the changed fields, the number under the series lock", () => {
    expect(changedFields(original, original)).toEqual([]);
    expect(changedFields({ ...original, number: "2", year: "1966" }, original)).toEqual([
      "series",
      "year",
    ]);
    expect(changedFields({ ...original, title: "Dune!", series: "D", number: "3" }, original)).toEqual([
      "title",
      "series",
    ]);
  });

  it("locks the changed fields on save", () => {
    expect(locksAfterSave(["year"], ["title", "year"])).toEqual(["title", "year"]);
    expect(locksAfterSave([], [])).toEqual([]);
  });

  it("keeps the first error of each field", () => {
    expect(
      errorsByField([
        { field: "year", message: "first" },
        { field: "year", message: "second" },
        { field: "isbn", message: "bad" },
      ]),
    ).toEqual({ year: "first", isbn: "bad" });
  });
});

describe("bulk form", () => {
  const shared = {
    authors: "Frank Herbert",
    series: null,
    language: "en",
    publisher: null,
    year: null,
    tags: null,
  };

  it("keeps untouched fields, sets edited ones and clears cleared ones", () => {
    const initial = bulkInitial(shared);
    expect(initial.authors).toBe("Frank Herbert");
    expect(initial.series).toBe("");
    const untouched = bulkText(initial, initial, new Set());
    expect(untouched.authors).toBe("keep");
    expect(bulkIsEmpty(untouched)).toBe(true);

    const text = bulkText(
      { ...initial, series: "Dune", renumber_from: "1", add_tags: "classic" },
      initial,
      new Set(["language"]),
    );
    expect(text.series).toEqual({ set: "Dune" });
    expect(text.language).toBe("clear");
    expect(text.renumber_from).toBe("1");
    expect(text.add_tags).toBe("classic");
    expect(bulkIsEmpty(text)).toBe(false);
    expect(bulkIsEmpty({ ...untouched, remove_tags: "old" })).toBe(false);
  });
});
