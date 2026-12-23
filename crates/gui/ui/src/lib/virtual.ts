// Virtual scrolling of the cover grid and the table: only the rows in view
// (plus a margin) are rendered, so 10,000 books scroll smoothly. Rows have a
// fixed height; the grid fits as many columns as the width allows.

/** Columns of `cellWidth` pixels separated by `gap` in `width` (at least 1). */
export function columnsFor(width: number, cellWidth: number, gap: number): number {
  return Math.max(1, Math.floor((width + gap) / (cellWidth + gap)));
}

/** The items to render and where. */
export interface Window {
  /** First item rendered. */
  first: number;
  /** One past the last item rendered. */
  end: number;
  /** Space above the first rendered row, in pixels. */
  before: number;
  /** Space below the last rendered row, in pixels. */
  after: number;
}

/**
 * The window of `count` items laid out `columns` per row of `rowHeight`
 * pixels, scrolled to `scrollTop` in a viewport `height` pixels high, with
 * `overscan` extra rows on each side.
 */
export function windowOf(
  count: number,
  columns: number,
  rowHeight: number,
  scrollTop: number,
  height: number,
  overscan = 2,
): Window {
  const rows = Math.ceil(count / columns);
  const firstRow = Math.max(0, Math.floor(scrollTop / rowHeight) - overscan);
  const lastRow = Math.min(rows, Math.ceil((scrollTop + height) / rowHeight) + overscan);
  const endRow = Math.max(firstRow, lastRow);
  return {
    first: Math.min(count, firstRow * columns),
    end: Math.min(count, endRow * columns),
    before: firstRow * rowHeight,
    after: Math.max(0, rows - endRow) * rowHeight,
  };
}

/**
 * The scroll position showing item `index` (unchanged when already in view),
 * for keyboard moves.
 */
export function scrollToShow(
  index: number,
  columns: number,
  rowHeight: number,
  scrollTop: number,
  height: number,
): number {
  const top = Math.floor(index / columns) * rowHeight;
  if (top < scrollTop) {
    return top;
  }
  if (top + rowHeight > scrollTop + height) {
    return Math.max(0, top + rowHeight - height);
  }
  return scrollTop;
}

/** Whole rows that fit in `height` (a page for PageUp / PageDown). */
export function pageRows(height: number, rowHeight: number): number {
  return Math.max(1, Math.floor(height / rowHeight));
}
