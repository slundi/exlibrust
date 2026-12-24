// Search matches (character ranges of a block's text, from core) split over
// the block's inlines, so each part is rendered marked or not.
import type { Inline } from "./api";

/** A range of characters (code points). */
export interface Range {
  start: number;
  end: number;
}

/** Part of an inline's text. */
export interface Segment {
  text: string;
  marked: boolean;
}

/** The segments of each inline, `ranges` counted over the inlines' joined text. */
export function splitInlines(inlines: readonly Inline[], ranges: readonly Range[]): Segment[][] {
  let offset = 0;
  return inlines.map((inline) => {
    const characters = Array.from(inline.text);
    const start = offset;
    offset += characters.length;
    const segments: Segment[] = [];
    let position = 0;
    const push = (end: number, marked: boolean) => {
      if (end > position) {
        segments.push({ text: characters.slice(position, end).join(""), marked });
        position = end;
      }
    };
    for (const range of ranges) {
      const from = Math.max(range.start - start, 0);
      const to = Math.min(range.end - start, characters.length);
      if (to <= 0 || from >= characters.length || to <= from) {
        continue;
      }
      push(from, false);
      push(to, true);
    }
    push(characters.length, false);
    return segments;
  });
}
