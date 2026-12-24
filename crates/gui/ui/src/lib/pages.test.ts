import { describe, expect, it } from "vitest";

import { firstVisible, pageCount, pageOf } from "./pages";

const rect = (left: number, top: number, right: number, bottom: number) => ({ left, top, right, bottom });

describe("pages", () => {
  const view = rect(0, 0, 800, 600);

  it("finds the first block in view", () => {
    const blocks = [
      { index: 0, rects: [rect(-1600, 0, -800, 300)] },
      { index: 1, rects: [rect(-800, 500, 0, 600), rect(0, 0, 800, 40)] },
      { index: 2, rects: [rect(0, 40, 800, 200)] },
    ];
    expect(firstVisible(blocks, view)).toBe(1);
    expect(firstVisible(blocks.slice(2), view)).toBe(2);
    // A box touching the edge by less than a pixel does not count.
    expect(firstVisible([{ index: 5, rects: [rect(799.5, 0, 900, 10)] }], view, 9)).toBe(9);
    expect(firstVisible([], view, 3)).toBe(3);
  });

  it("counts pages and finds the page of a box", () => {
    expect(pageCount(2400, 800)).toBe(3);
    expect(pageCount(1650, 800)).toBe(3);
    expect(pageCount(1600.5, 800)).toBe(2);
    expect(pageCount(0, 800)).toBe(1);
    expect(pageCount(100, 0)).toBe(1);
    expect(pageOf(0, 800, 3)).toBe(0);
    expect(pageOf(799.5, 800, 3)).toBe(1);
    expect(pageOf(1700, 800, 3)).toBe(2);
    expect(pageOf(9000, 800, 3)).toBe(2);
    expect(pageOf(-50, 800, 3)).toBe(0);
    expect(pageOf(100, 0, 3)).toBe(0);
  });
});
