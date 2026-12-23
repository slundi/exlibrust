import { describe, expect, it } from "vitest";

import { columnsFor, pageRows, scrollToShow, windowOf } from "./virtual";

describe("virtual scrolling", () => {
  it("fits columns in the width", () => {
    expect(columnsFor(1000, 150, 16)).toBe(6);
    expect(columnsFor(100, 150, 16)).toBe(1);
    expect(columnsFor(316, 150, 16)).toBe(2);
  });

  it("renders only the rows in view of 10,000 books", () => {
    const window = windowOf(10_000, 6, 250, 50_000, 800, 1);
    expect(window.first).toBe(199 * 6);
    expect(window.end).toBe(205 * 6);
    expect(window.end - window.first).toBeLessThan(60);
    expect(window.before).toBe(199 * 250);
    const rows = Math.ceil(10_000 / 6);
    expect(window.before + (205 - 199) * 250 + window.after).toBe(rows * 250);
  });

  it("clamps at both ends and handles an empty list", () => {
    expect(windowOf(10, 3, 100, 0, 1000)).toEqual({ first: 0, end: 10, before: 0, after: 0 });
    expect(windowOf(0, 3, 100, 0, 500)).toEqual({ first: 0, end: 0, before: 0, after: 0 });
    const scrolledPast = windowOf(10, 1, 100, 5000, 300, 0);
    expect(scrolledPast.first).toBeLessThanOrEqual(scrolledPast.end);
    expect(scrolledPast.end).toBe(10);
  });

  it("scrolls just enough to show an item", () => {
    expect(scrollToShow(0, 4, 100, 300, 400)).toBe(0);
    expect(scrollToShow(16, 4, 100, 0, 400)).toBe(100);
    expect(scrollToShow(9, 4, 100, 100, 400)).toBe(100);
    expect(pageRows(450, 100)).toBe(4);
    expect(pageRows(50, 100)).toBe(1);
  });
});
