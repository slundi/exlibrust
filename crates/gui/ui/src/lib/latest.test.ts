import { afterEach, describe, expect, it, vi } from "vitest";

import { Latest, debounce } from "./latest";

describe("latest", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("keeps only the newest generation", () => {
    const latest = new Latest();
    const first = latest.next();
    const second = latest.next();
    expect(latest.isCurrent(first)).toBe(false);
    expect(latest.isCurrent(second)).toBe(true);
  });

  it("debounces to the last call and cancels", () => {
    vi.useFakeTimers();
    const calls: string[] = [];
    const search = debounce((text: string) => calls.push(text), 100);
    search("d");
    search("du");
    vi.advanceTimersByTime(99);
    expect(calls).toEqual([]);
    search("dune");
    vi.advanceTimersByTime(100);
    expect(calls).toEqual(["dune"]);
    search("saga");
    search.cancel();
    vi.advanceTimersByTime(200);
    expect(calls).toEqual(["dune"]);
  });
});
