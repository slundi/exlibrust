<!-- One chapter laid out as pages (CSS columns, one screen wide, shifted by
     a transform) or as a scrolling column. The parent drives it through the
     exported `show`, `turn` and `place`; a turn past the chapter's edge calls
     `onedge`. Relayouts (resize, settings, images loading) keep the block at
     the top of the view, as the TUI keeps it across resizes. -->
<script lang="ts">
  import { tick } from "svelte";

  import DocumentView from "../common/DocumentView.svelte";
  import type { Document } from "../lib/api";
  import type { Range } from "../lib/highlight";
  import { firstVisible, pageCount, pageOf } from "../lib/pages";
  import { type ChapterTarget as Target, type ReaderSettings, withinChapter } from "../lib/reader";
  import { properties } from "../lib/style";

  let {
    document,
    settings,
    image,
    onlink,
    marks,
    current = null,
    onedge,
    onmoved,
  }: {
    document: Document;
    settings: ReaderSettings;
    image: (href: string) => string | null;
    onlink: (href: string) => void;
    marks?: ReadonlyMap<number, readonly Range[]>;
    current?: number | null;
    /** A turn went past the chapter's first (-1) or last (1) page. */
    onedge: (step: 1 | -1) => void;
    /** The place read changed (page turn, scroll, relayout). */
    onmoved: () => void;
  } = $props();

  /** Wheel turns are at least this far apart (ms). */
  const WHEEL_INTERVAL = 350;

  let viewport: HTMLDivElement | undefined = $state();
  let flow: HTMLDivElement | undefined = $state();
  let width = $state(0);
  let height = $state(0);
  let page = $state(0);
  let pages = $state(1);
  let gap = $state(0);
  /** What stays at the top of the view across relayouts: the last target, then the first block in view after turns and scrolls. */
  let anchor: Target = "start";
  /** Number of the latest `show`: an older one still waiting stops. */
  let shows = 0;
  let lastWheel = 0;

  const paged = $derived(settings.mode === "pages");

  function blockElement(block: number): HTMLElement | null {
    const elements = flow?.querySelectorAll<HTMLElement>("[data-block]") ?? [];
    let found: HTMLElement | null = null;
    for (const element of elements) {
      if (Number(element.dataset.block) > block) {
        break;
      }
      found = element;
    }
    return found;
  }

  /** Columns: gap so that one column fills each screen; pages from the last box. */
  async function measure() {
    if (!flow || !viewport) {
      return;
    }
    gap = paged ? Math.max(viewport.clientWidth - flow.clientWidth, 0) : 0;
    await tick();
    if (!paged) {
      pages = 1;
      return;
    }
    const stride = viewport.clientWidth;
    const last = flow.lastElementChild?.lastElementChild ?? flow.lastElementChild;
    const rects = last ? Array.from(last.getClientRects()) : [];
    const flowLeft = flow.getBoundingClientRect().left;
    const right = rects.reduce((widest, rect) => Math.max(widest, rect.right), flowLeft);
    pages = pageCount(right - flowLeft, stride);
    page = Math.min(page, pages - 1);
  }

  /** Puts `target` at the top of the view. */
  export async function show(target: Target) {
    anchor = target;
    shows += 1;
    const run = shows;
    await tick();
    await measure();
    if (run !== shows || !flow || !viewport) {
      return;
    }
    if (paged) {
      if (target === "start") {
        page = 0;
      } else if (target === "end") {
        page = pages - 1;
      } else {
        const element = blockElement(target.block);
        const rect = element?.getClientRects()[0];
        const offset = rect ? rect.left - flow.getBoundingClientRect().left : 0;
        page = pageOf(offset, viewport.clientWidth, pages);
      }
    } else if (target === "start") {
      viewport.scrollTop = 0;
    } else if (target === "end") {
      viewport.scrollTop = viewport.scrollHeight;
    } else {
      blockElement(target.block)?.scrollIntoView({ block: "start" });
    }
    await tick();
    if (run === shows) {
      onmoved();
    }
  }

  /** Turns a page (a screen in scroll mode); past the edge, `onedge`. */
  export async function turn(step: 1 | -1) {
    if (!viewport) {
      return;
    }
    if (paged) {
      const next = page + step;
      if (next < 0 || next >= pages) {
        onedge(step);
        return;
      }
      page = next;
    } else {
      const atEnd = viewport.scrollTop + viewport.clientHeight >= viewport.scrollHeight - 2;
      if ((step > 0 && atEnd) || (step < 0 && viewport.scrollTop <= 0)) {
        onedge(step);
        return;
      }
      const lineHeight = settings.fontSize * 1.6;
      viewport.scrollBy({ top: step * Math.max(viewport.clientHeight - 2 * lineHeight, lineHeight) });
    }
    await tick();
    anchor = { block: topBlock() };
    onmoved();
  }

  /** The first block in view. */
  function topBlock(): number {
    if (!flow || !viewport) {
      return 0;
    }
    const blocks = Array.from(flow.querySelectorAll<HTMLElement>("[data-block]"), (element) => ({
      index: Number(element.dataset.block),
      rects: Array.from(element.getClientRects()),
    }));
    return firstVisible(blocks, viewport.getBoundingClientRect(), typeof anchor === "object" ? anchor.block : 0);
  }

  /** The place read: first block in view and the part of the chapter read. */
  export function place(): { block: number; within: number } {
    return {
      block: topBlock(),
      within: withinChapter(settings.mode, {
        page,
        pages,
        scrollTop: viewport?.scrollTop ?? 0,
        height: viewport?.clientHeight ?? 0,
        scrollHeight: viewport?.scrollHeight ?? 0,
      }),
    };
  }

  // Size and settings changes lay the chapter out again on the same block.
  $effect(() => {
    void [width, height, settings.fontSize, settings.width, settings.margin, settings.mode];
    show(anchor);
  });

  let pendingLayout = 0;
  function imageLoaded() {
    cancelAnimationFrame(pendingLayout);
    pendingLayout = requestAnimationFrame(() => show(anchor));
  }

  function clicked(event: MouseEvent) {
    if (!paged || !viewport || (event.target as HTMLElement).closest("button, a")) {
      return;
    }
    const bounds = viewport.getBoundingClientRect();
    const fraction = (event.clientX - bounds.left) / bounds.width;
    if (fraction < 0.3) {
      turn(-1);
    } else if (fraction > 0.7) {
      turn(1);
    }
  }

  function wheeled(event: WheelEvent) {
    // The paged view does not scroll: the wheel only turns pages (the
    // listener is passive, nothing to prevent).
    if (!paged || Math.abs(event.deltaY) < 1) {
      return;
    }
    if (event.timeStamp - lastWheel >= WHEEL_INTERVAL) {
      lastWheel = event.timeStamp;
      turn(event.deltaY > 0 ? 1 : -1);
    }
  }

  let pendingScroll = 0;
  function scrolled() {
    if (!paged) {
      cancelAnimationFrame(pendingScroll);
      pendingScroll = requestAnimationFrame(() => {
        anchor = { block: topBlock() };
        onmoved();
      });
    }
  }
</script>

<!-- Page turns by clicking the sides of a page: the keys do the same (Reader). -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div
  class={["viewport", paged ? "pages" : "scroll"]}
  bind:this={viewport}
  bind:clientWidth={width}
  bind:clientHeight={height}
  onclick={clicked}
  onwheel={wheeled}
  onscroll={scrolled}
  onloadcapture={imageLoaded}
>
  <div
    class="flow"
    bind:this={flow}
    {@attach properties({
      "--font-size": `${settings.fontSize}px`,
      "--margin": `${settings.margin}ch`,
      "--max-width": settings.width === 0 ? "100%" : `${settings.width}ch`,
      "--gap": `${gap}px`,
      "--shift": `${-page * width}px`,
      "--image-height": paged ? `${Math.max(height - 80, 100)}px` : "80vh",
    })}
  >
    <DocumentView {document} {image} {onlink} links="all" {marks} {current} />
  </div>
</div>
{#if paged}
  <p class="folio muted" aria-live="polite">{page + 1} / {pages}</p>
{/if}

<style>
  .viewport {
    position: relative;
    height: 100%;
    box-sizing: border-box;
  }

  .viewport.pages {
    overflow: hidden;
    padding-bottom: 1.6rem;
  }

  .viewport.scroll {
    overflow-y: auto;
  }

  .flow {
    box-sizing: border-box;
    font-size: var(--font-size);
    line-height: 1.6;
    width: min(100% - 2 * var(--margin), var(--max-width));
    margin-inline: auto;
  }

  .pages .flow {
    height: calc(100% - 2rem);
    margin-block: 1rem;
    column-width: 100vw;
    column-count: auto;
    column-gap: var(--gap);
    column-fill: auto;
    transform: translateX(var(--shift));
  }

  .scroll .flow {
    padding-block: 1.5rem 40vh;
  }

  .folio {
    position: absolute;
    bottom: 0.3rem;
    left: 0;
    right: 0;
    margin: 0;
    text-align: center;
    font-size: 0.8rem;
    pointer-events: none;
  }
</style>
