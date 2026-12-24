<!-- Cover grid, virtualised: only the rows in view are rendered, so 10,000
     books scroll smoothly. Keyboard handling is the library's; the grid
     reports its columns and page size and keeps the cursor in view. -->
<script lang="ts">
  import Cover from "../common/Cover.svelte";
  import type { BookId, BookSummary } from "../lib/api";
  import { authorsLabel, titleOf } from "../lib/format";
  import type { Modifiers } from "../lib/selection";
  import { properties } from "../lib/style";
  import { columnsFor, pageRows as rowsIn, scrollToShow, windowOf } from "../lib/virtual";

  let {
    books,
    selected,
    cursor,
    coverVersion,
    onpick,
    onopen,
    columns = $bindable(1),
    pageRows = $bindable(1),
  }: {
    books: BookSummary[];
    selected: ReadonlySet<BookId>;
    cursor: number;
    coverVersion: number;
    onpick: (index: number, modifiers: Modifiers) => void;
    /** A double click on a book. */
    onopen: (index: number) => void;
    columns?: number;
    pageRows?: number;
  } = $props();

  const CELL_WIDTH = 140;
  const GAP = 16;
  const PADDING = 16;
  const ROW_HEIGHT = 262;

  /** A click on a book (one handler for all, found by `data-index`). */
  function picked(event: MouseEvent) {
    const cell = (event.target as HTMLElement).closest<HTMLElement>("[data-index]");
    if (cell) {
      onpick(Number(cell.dataset.index), { toggle: event.ctrlKey || event.metaKey, range: event.shiftKey });
    }
  }

  function opened(event: MouseEvent) {
    const cell = (event.target as HTMLElement).closest<HTMLElement>("[data-index]");
    if (cell) {
      onopen(Number(cell.dataset.index));
    }
  }

  let viewport: HTMLDivElement | undefined = $state();
  let width = $state(0);
  let height = $state(0);
  let scrollTop = $state(0);

  $effect(() => {
    columns = columnsFor(width - 2 * PADDING, CELL_WIDTH, GAP);
    pageRows = rowsIn(height, ROW_HEIGHT);
  });

  const shown = $derived(windowOf(books.length, columns, ROW_HEIGHT, scrollTop, height));

  $effect(() => {
    if (viewport && cursor >= 0) {
      const top = scrollToShow(cursor, columns, ROW_HEIGHT, viewport.scrollTop, height);
      if (top !== viewport.scrollTop) {
        viewport.scrollTop = top;
      }
    }
  });
</script>

<div
  class="viewport"
  bind:this={viewport}
  bind:clientWidth={width}
  bind:clientHeight={height}
  onscroll={() => (scrollTop = viewport?.scrollTop ?? 0)}
>
  <!-- Keys are handled for the whole window by Library (desktop navigation). -->
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <div
    class="grid"
    role="listbox"
    aria-label="Books"
    aria-multiselectable="true"
    tabindex="-1"
    onclick={picked}
    ondblclick={opened}
    {@attach properties({
      "--columns": columns,
      "--cell-width": `${CELL_WIDTH}px`,
      "--gap": `${GAP}px`,
      "--padding": `${PADDING}px`,
      "--row-height": `${ROW_HEIGHT}px`,
      "--before": `${shown.before}px`,
      "--after": `${shown.after}px`,
    })}
  >
    {#each books.slice(shown.first, shown.end) as book, offset (book.id)}
      {const index = $derived(shown.first + offset)}
      <div
        class={{ cell: true, selected: selected.has(book.id), cursor: index === cursor }}
        role="option"
        tabindex="-1"
        aria-selected={selected.has(book.id)}
        data-index={index}
      >
        <div class="frame">
          <Cover id={book.id} version={coverVersion} title={titleOf(book)} />
          {#if book.missing}
            <span class="badge missing" title="The file is missing">missing</span>
          {/if}
        </div>
        <div class="title" title={titleOf(book)}>{titleOf(book)}</div>
        <div class="author muted">{authorsLabel(book.authors)}</div>
      </div>
    {/each}
  </div>
</div>

<style>
  .viewport {
    height: 100%;
    overflow-y: auto;
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(var(--columns), var(--cell-width));
    grid-auto-rows: var(--row-height);
    column-gap: var(--gap);
    justify-content: start;
    padding: var(--before) var(--padding) var(--after);
    outline: none;
  }

  .cell {
    box-sizing: border-box;
    padding: 6px;
    margin-bottom: 6px;
    border-radius: 6px;
    border: 2px solid transparent;
    user-select: none;
    cursor: default;
    outline: none;
  }

  .cell.selected {
    background: var(--selection);
  }

  .cell.cursor {
    border-color: var(--cursor);
  }

  .frame {
    position: relative;
    height: 186px;
  }

  .frame .badge {
    position: absolute;
    top: 4px;
    left: 4px;
    background: var(--bg);
  }

  .title,
  .author {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 0.85rem;
  }

  .title {
    margin-top: 4px;
    font-weight: 600;
  }
</style>
