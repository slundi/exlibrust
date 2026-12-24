import { describe, expect, it } from "vitest";

import type { BookMetadata, Candidate, Scored } from "./api";
import {
  appliedText,
  candidateTitle,
  changesAnything,
  fetchSummary,
  missingKeyNotes,
  percent,
  pickKey,
  providerName,
  queryText,
  resultRows,
  scoreReasons,
} from "./fetch";

const METADATA: BookMetadata = {
  title: "Dune",
  authors: ["Frank Herbert"],
  synopsis: null,
  isbn: null,
  language: "en",
  publisher: null,
  series: "Dune",
  series_index: 1,
  tags: [],
  year: 1965,
};

const score = (overrides: Partial<Scored["score"]> = {}): Scored["score"] => ({
  total: 0.9,
  isbn: null,
  title: 1,
  authors: null,
  year: null,
  volume: null,
  ...overrides,
});

describe("providerName", () => {
  it("names the known providers and keeps the others", () => {
    expect(providerName("googlebooks")).toBe("Google Books");
    expect(providerName("jikan")).toBe("MyAnimeList");
    expect(providerName("other")).toBe("other");
  });
});

describe("scoreReasons", () => {
  it("lists the title alone when nothing else is known", () => {
    expect(scoreReasons(score({ title: 0.876 }))).toEqual(["title 88%"]);
  });

  it("adds authors, year, ISBN and a different volume", () => {
    expect(scoreReasons(score({ authors: 1, year: 0.5, isbn: false, volume: false }))).toEqual([
      "title 100%",
      "authors 100%",
      "year 50%",
      "other ISBN",
      "other volume",
    ]);
    expect(scoreReasons(score({ isbn: true, volume: true }))).toEqual(["title 100%", "same ISBN"]);
  });

  it("rounds percentages", () => {
    expect(percent(0.004)).toBe("0%");
    expect(percent(0.995)).toBe("100%");
  });
});

describe("candidateTitle", () => {
  const candidate = (title: string | null, series: string | null): Candidate => ({
    provider: "anilist",
    provider_id: "1",
    metadata: { ...METADATA, title, series },
    cover_url: null,
  });

  it("falls back on the series, then Untitled", () => {
    expect(candidateTitle(candidate("Berserk", null))).toBe("Berserk");
    expect(candidateTitle(candidate(" ", "Saga"))).toBe("Saga");
    expect(candidateTitle(candidate(null, null))).toBe("Untitled");
  });
});

describe("queryText", () => {
  it("says what was searched", () => {
    expect(queryText({ isbn: "9780441172719" })).toBe("Searched ISBN 9780441172719");
    expect(queryText({ text: { title: "Dune", author: "Frank Herbert" } })).toBe("Searched “Dune” by Frank Herbert");
    expect(queryText({ text: { title: "Dune", author: null } })).toBe("Searched “Dune”");
    expect(queryText(null)).toContain("Nothing to search");
  });
});

describe("missingKeyNotes", () => {
  it("names the setting to fill in", () => {
    expect(missingKeyNotes(["comicvine"])).toEqual(["Comic Vine was not asked: set comic_vine_key in [online]."]);
    expect(missingKeyNotes(["other"])).toEqual(["other was not asked: it needs an API key."]);
    expect(missingKeyNotes([])).toEqual([]);
  });
});

describe("resultRows", () => {
  it("shows the fields with a value, changed and locked ones marked", () => {
    const rows = resultRows(METADATA, ["year"], ["title"]);
    expect(rows.map((row) => row.field)).toEqual(["title", "authors", "series", "year", "language"]);
    expect(rows.find((row) => row.field === "series")?.value).toBe("Dune #1");
    expect(rows.find((row) => row.field === "year")).toEqual({
      field: "year",
      label: "Year",
      value: "1965",
      changed: true,
      locked: false,
    });
    expect(rows.find((row) => row.field === "title")?.locked).toBe(true);
  });

  it("adds the synopsis only when it changes", () => {
    const withSynopsis = { ...METADATA, synopsis: "Spice." };
    expect(resultRows(withSynopsis, [], []).some((row) => row.field === "synopsis")).toBe(false);
    expect(resultRows(withSynopsis, ["synopsis"], []).at(-1)).toMatchObject({ field: "synopsis", value: "new", changed: true });
  });
});

describe("changesAnything", () => {
  it("counts an added cover as a change", () => {
    expect(changesAnything([], null)).toBe(false);
    expect(changesAnything([], 2)).toBe(true);
    expect(changesAnything(["year"], null)).toBe(true);
  });
});

describe("appliedText", () => {
  it("reports the fields and the cover", () => {
    expect(appliedText({ changed: ["year"], cover_added: false, cover_error: null })).toEqual({
      text: "Metadata updated (1 field)",
      error: false,
    });
    expect(appliedText({ changed: ["year", "tags"], cover_added: true, cover_error: null }).text).toBe(
      "Metadata updated (2 fields), cover added",
    );
    expect(appliedText({ changed: [], cover_added: true, cover_error: null }).text).toBe("Cover added");
  });

  it("reports a cover that could not be added as an error", () => {
    expect(appliedText({ changed: [], cover_added: false, cover_error: "timeout" })).toEqual({
      text: "Cannot add the cover: timeout",
      error: true,
    });
    expect(appliedText({ changed: ["year"], cover_added: false, cover_error: "timeout" }).text).toBe(
      "Metadata updated (1 field); cannot add the cover: timeout",
    );
  });
});

describe("fetchSummary", () => {
  it("lists only the outcomes seen", () => {
    expect(fetchSummary({ updated: [], covers: 0, unchanged: 0, unsure: 0, failed: 0 })).toEqual(["Updated 0 books"]);
    expect(fetchSummary({ updated: [1, 2], covers: 1, unchanged: 3, unsure: 4, failed: 5 })).toEqual([
      "Updated 2 books",
      "1 cover added",
      "3 already up to date",
      "4 without a certain match (fetch each one to choose)",
      "5 failed (see the log)",
    ]);
  });
});

describe("pickKey", () => {
  it("moves within the candidates and applies on Enter", () => {
    expect(pickKey("ArrowDown", 0, 3)).toEqual({ kind: "select", index: 1 });
    expect(pickKey("ArrowDown", 2, 3)).toEqual({ kind: "select", index: 2 });
    expect(pickKey("ArrowUp", 0, 3)).toEqual({ kind: "select", index: 0 });
    expect(pickKey("End", 0, 3)).toEqual({ kind: "select", index: 2 });
    expect(pickKey("Home", 2, 3)).toEqual({ kind: "select", index: 0 });
    expect(pickKey("Enter", 1, 3)).toEqual({ kind: "apply" });
    expect(pickKey("x", 1, 3)).toBeNull();
    expect(pickKey("ArrowDown", 0, 0)).toBeNull();
  });
});
