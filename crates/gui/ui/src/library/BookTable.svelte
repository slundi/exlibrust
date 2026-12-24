<!-- Table view (the TUI's columns), virtualised like the grid; a click on a
     heading sorts by it, again to reverse. -->
<script lang="ts">
  import type { BookId, BookSummary, SortKey } from "../lib/api";
  import { authorsLabel, formatNumber, titleOf } from "../lib/format";
  import type { Modifiers } from "../lib/selection";
  import { properties } from "../lib/style";
  import { pageRows as rowsIn, scrollToShow, windowOf } from "../lib/virtual";

  let {
    books,
    selected,
    cursor,
    sort,
    descending,
    onpick,
    onopen,
    onsort,
    pageRows = $bindable(1),
  }: {
    books: BookSummary[];
    selected: ReadonlySet<BookId>;
    cursor: number;
    sort: SortKey;
    descending: boolean;
    onpick: (index: number, modifiers: Modifiers) => void;
    /** A double click on a book. */
    onopen: (index: number) => void;
    onsort: (key: SortKey) => void;
    pageRows?: number;
  } = $props();

  const ROW_HEIGHT = 28;
  const HEADINGS: { label: string; sort: SortKey | null; class: string }[] = [
    { label: "Title", sort: "title", class: "title" },
    { label: "Author", sort: "author", class: "author" },
    { label: "Series", sort: "series", class: "series" },
    { label: "#", sort: null, class: "number" },
    { label: "Lang", sort: null, class: "language" },
    { label: "Format", sort: null, class: "format" },
  ];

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
  let height = $state(0);
  let scrollTop = $state(0);

  $effect(() => {
    pageRows = rowsIn(height, ROW_HEIGHT);
  });

  const shown = $derived(windowOf(books.length, 1, ROW_HEIGHT, scrollTop, height));

  $effect(() => {
    if (viewport && cursor >= 0) {
      const top = scrollToShow(cursor, 1, ROW_HEIGHT, viewport.scrollTop, height);
      if (top !== viewport.scrollTop) {
        viewport.scrollTop = top;
      }
    }
  });
</script>

<div class="table">
  <div class="row heading">
    {#each HEADINGS as heading (heading.label)}
      {#if heading.sort}
        {const key = $derived(heading.sort)}
        <button type="button" class={["cell", heading.class]} onclick={() => onsort(key)}>
          {heading.label}
          {#if sort === key}<span aria-label={descending ? "descending" : "ascending"}>{descending ? "▼" : "▲"}</span>{/if}
        </button>
      {:else}
        <span class={["cell", heading.class]}>{heading.label}</span>
      {/if}
    {/each}
  </div>
  <div
    class="viewport"
    bind:this={viewport}
    bind:clientHeight={height}
    onscroll={() => (scrollTop = viewport?.scrollTop ?? 0)}
  >
    <!-- Keys are handled for the whole window by Library (desktop navigation). -->
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div
      class="rows"
      role="listbox"
      aria-label="Books"
      aria-multiselectable="true"
      tabindex="-1"
      onclick={picked}
      ondblclick={opened}
      {@attach properties({
        "--row-height": `${ROW_HEIGHT}px`,
        "--before": `${shown.before}px`,
        "--after": `${shown.after}px`,
      })}
    >
      {#each books.slice(shown.first, shown.end) as book, offset (book.id)}
        {const index = $derived(shown.first + offset)}
        <div
          class={{ row: true, selected: selected.has(book.id), cursor: index === cursor }}
          role="option"
          tabindex="-1"
          aria-selected={selected.has(book.id)}
          data-index={index}
        >
          <span class="cell title">
            {#if book.missing}<span class="badge missing" title="The file is missing">missing</span>{/if}
            {titleOf(book)}
          </span>
          <span class="cell author">{authorsLabel(book.authors)}</span>
          <span class="cell series">{book.series ?? ""}</span>
          <span class="cell number">{book.series_index === null ? "" : formatNumber(book.series_index)}</span>
          <span class="cell language">{book.language ?? ""}</span>
          <span class="cell format">{book.format ?? ""}</span>
        </div>
      {/each}
    </div>
  </div>
</div>

<style>
  .table {
    display: flex;
    flex-direction: column;
    height: 100%;
  }

  .viewport {
    flex: 1;
    overflow-y: auto;
  }

  .rows {
    padding: var(--before) 0 var(--after);
    outline: none;
  }

  .row {
    display: grid;
    grid-template-columns: minmax(10rem, 3fr) minmax(6rem, 2fr) minmax(6rem, 2fr) 3.5rem 3.5rem 4rem;
    height: var(--row-height);
    align-items: center;
    padding: 0 0.5rem;
    user-select: none;
    cursor: default;
    border: 1px solid transparent;
    box-sizing: border-box;
    outline: none;
  }

  .row.heading {
    height: 30px;
    border-bottom: 1px solid var(--border);
    background: var(--panel);
    font-weight: 600;
  }

  .heading button {
    border: none;
    background: none;
    padding: 0;
    text-align: left;
    font-weight: 600;
  }

  .row.selected {
    background: var(--selection);
  }

  .row.cursor {
    border-color: var(--cursor);
  }

  .cell {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    padding-right: 0.5rem;
  }

  .number {
    text-align: right;
  }
</style>
