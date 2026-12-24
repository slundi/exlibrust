import { describe, expect, it } from "vitest";

import {
  DEFAULT_COMIC,
  clampZoom,
  displayOrder,
  neighbours,
  nextFit,
  pageLabel,
  parsePage,
  readComicSettings,
  scrollAfterZoom,
  spreadSize,
  withinComic,
  zoomBy,
} from "./comic";

describe("comic settings", () => {
  it("reads stored settings and ignores bad ones", () => {
    expect(readComicSettings(null)).toEqual(DEFAULT_COMIC);
    expect(readComicSettings("{")).toEqual(DEFAULT_COMIC);
    expect(readComicSettings("7")).toEqual(DEFAULT_COMIC);
    expect(readComicSettings(JSON.stringify({ double: true, fit: "width", strip: true }))).toEqual({
      double: true,
      fit: "width",
      strip: true,
    });
    expect(readComicSettings(JSON.stringify({ double: "yes", fit: "zoom" }))).toEqual(DEFAULT_COMIC);
  });

  it("cycles fits and bounds the zoom", () => {
    expect(nextFit("page")).toBe("width");
    expect(nextFit("width")).toBe("height");
    expect(nextFit("height")).toBe("page");
    expect(zoomBy(100, 1)).toBe(125);
    expect(zoomBy(100, -1)).toBe(100);
    expect(zoomBy(375, 4)).toBe(400);
    expect(zoomBy(250, 0)).toBe(100);
    expect(clampZoom(162.6)).toBe(163);
    expect(clampZoom(50)).toBe(100);
    expect(clampZoom(900)).toBe(400);
    expect(clampZoom(Number.NaN)).toBe(100);
  });
});

describe("spread size", () => {
  const view = { width: 1000, height: 600 };

  it("fits a page, its width or its height", () => {
    expect(spreadSize([[400, 600]], view, "page", 100)).toEqual({ height: 600, widths: [400] });
    expect(spreadSize([[400, 600]], view, "width", 100)).toEqual({ height: 1500, widths: [1000] });
    expect(spreadSize([[2000, 1000]], view, "height", 100)).toEqual({ height: 600, widths: [1200] });
    expect(spreadSize([[2000, 1000]], view, "page", 100).height).toBe(500);
  });

  it("puts pages of different sizes at one height and zooms", () => {
    const size = spreadSize([[400, 600], [800, 1200]], view, "page", 200);
    expect(size.height).toBe(1200);
    expect(size.widths).toEqual([800, 800]);
    // Unknown sizes count as portrait pages.
    expect(spreadSize([null], { width: 200, height: 900 }, "page", 100)).toEqual({ height: 300, widths: [200] });
    expect(spreadSize([], view, "page", 100).height).toBe(600);
  });
});

describe("page order and prefetch", () => {
  it("reverses spreads in manga order", () => {
    expect(displayOrder([3, 4], true)).toEqual([4, 3]);
    expect(displayOrder([3, 4], false)).toEqual([3, 4]);
  });

  it("prefetches the pages around the spread", () => {
    expect(neighbours({ pages: [3, 4], next: 5, previous: 1 }, true, 10)).toEqual([5, 6, 1, 2]);
    expect(neighbours({ pages: [0], next: 1, previous: null }, false, 10)).toEqual([1]);
    expect(neighbours({ pages: [9], next: null, previous: 8 }, true, 10)).toEqual([8]);
  });

  it("measures progress, labels and parses pages", () => {
    expect(withinComic([4, 5], 10)).toBe(0.6);
    expect(withinComic([], 10)).toBe(0);
    expect(pageLabel(0)).toBe("Page 1");
    expect(parsePage(" 3 ", 10)).toBe(2);
    expect(parsePage("0", 10)).toBeNull();
    expect(parsePage("11", 10)).toBeNull();
    expect(parsePage("2.5", 10)).toBeNull();
    expect(parsePage("", 10)).toBeNull();
  });

  it("keeps the centre in place when zooming", () => {
    const view = { width: 100, height: 100 };
    expect(scrollAfterZoom({ left: 0, top: 0 }, view, { width: 100, height: 100 }, { width: 200, height: 200 })).toEqual({
      left: 50,
      top: 50,
    });
    expect(scrollAfterZoom({ left: 50, top: 0 }, view, { width: 200, height: 100 }, { width: 100, height: 100 })).toEqual({
      left: 0,
      top: 0,
    });
    expect(scrollAfterZoom({ left: 0, top: 0 }, view, { width: 0, height: 0 }, { width: 300, height: 300 })).toEqual({
      left: 100,
      top: 100,
    });
  });
});
