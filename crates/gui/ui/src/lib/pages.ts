// Geometry of the chapter view, from measured rectangles (no DOM access, so
// it is testable): the first block in view, the page of a block, page counts.

/** A rectangle in viewport pixels. */
export interface Rect {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/** A block and the boxes it covers (several when split across columns or lines). */
export interface MeasuredBlock {
  index: number;
  rects: readonly Rect[];
}

/** Pixels a box must show in the view to count. */
const SLACK = 1;

const overlaps = (rect: Rect, view: Rect) =>
  rect.right > view.left + SLACK &&
  rect.left < view.right - SLACK &&
  rect.bottom > view.top + SLACK &&
  rect.top < view.bottom - SLACK;

/** The first block (in document order) with a box in `view`; `fallback` when none is. */
export function firstVisible(blocks: readonly MeasuredBlock[], view: Rect, fallback = 0): number {
  return blocks.find((block) => block.rects.some((rect) => overlaps(rect, view)))?.index ?? fallback;
}

/** Pages of a column flow whose last box ends `right` pixels from its start, one page every `stride` pixels. */
export function pageCount(right: number, stride: number): number {
  return stride > 0 ? Math.max(1, Math.floor((right - SLACK) / stride) + 1) : 1;
}

/** The page holding a box that starts `offset` pixels from the start of the flow. */
export function pageOf(offset: number, stride: number, pages: number): number {
  if (stride <= 0) {
    return 0;
  }
  return Math.min(Math.max(Math.floor((offset + SLACK) / stride), 0), Math.max(pages - 1, 0));
}
