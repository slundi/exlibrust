<!-- Thumbnail strip of a comic (always left to right, page 1 first): small
     JPEGs made by the Rust side, only the slots in view rendered (a long
     manga scrolls smoothly), the pages shown marked and kept in view. -->
<script lang="ts">
  import { type BookId, pageThumbnailUrl } from "../lib/api";
  import { pageLabel } from "../lib/comic";
  import { properties } from "../lib/style";
  import { scrollToShow, windowOf } from "../lib/virtual";

  let {
    id,
    pages,
    shown,
    onpick,
  }: { id: BookId; pages: number; shown: readonly number[]; onpick: (page: number) => void } = $props();

  /** Width of one slot (thumbnail and gap), in pixels. */
  const SLOT = 92;

  let strip: HTMLElement | undefined = $state();
  let width = $state(0);
  let scrollLeft = $state(0);
  let failed: number[] = $state([]);

  const slots = $derived(windowOf(pages, 1, SLOT, scrollLeft, width, 3));
  const indexes = $derived(Array.from({ length: slots.end - slots.first }, (_, offset) => slots.first + offset));

  // Keeps the first page shown in view.
  $effect(() => {
    const first = shown[0];
    if (strip && first !== undefined) {
      const left = scrollToShow(first, 1, SLOT, strip.scrollLeft, width);
      if (left !== strip.scrollLeft) {
        strip.scrollLeft = left;
      }
    }
  });
</script>

<nav
  class="strip"
  aria-label="Pages"
  bind:this={strip}
  bind:clientWidth={width}
  onscroll={() => (scrollLeft = strip?.scrollLeft ?? 0)}
>
  <ol class="track" {@attach properties({ "--before": `${slots.before}px`, "--after": `${slots.after}px`, "--slot": `${SLOT}px` })}>
    {#each indexes as page (page)}
      <li>
        <button
          type="button"
          class={{ current: shown.includes(page) }}
          title={pageLabel(page)}
          aria-current={shown.includes(page) ? "page" : undefined}
          onclick={() => onpick(page)}
        >
          {#if failed.includes(page)}
            <span class="missing muted">?</span>
          {:else}
            <img src={pageThumbnailUrl(id, page)} alt="" loading="lazy" onerror={() => (failed = [...failed, page])} />
          {/if}
          <span class="number">{page + 1}</span>
        </button>
      </li>
    {/each}
  </ol>
</nav>

<style>
  .strip {
    overflow-x: auto;
    overflow-y: hidden;
    border-top: 1px solid var(--border);
    background: var(--panel);
  }

  .track {
    display: flex;
    list-style: none;
    margin: 0;
    padding: 0.4rem 0;
    padding-inline: var(--before) var(--after);
  }

  li {
    flex: none;
    width: var(--slot);
    display: flex;
    justify-content: center;
  }

  button {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.15rem;
    width: calc(var(--slot) - 12px);
    padding: 3px;
    border: 2px solid transparent;
    background: none;
  }

  button.current {
    border-color: var(--accent);
  }

  img,
  .missing {
    width: 100%;
    height: 110px;
    object-fit: contain;
  }

  .missing {
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--placeholder);
  }

  .number {
    font-size: 0.75rem;
  }
</style>
