<!-- Comic and manga reader: spreads and manga order from core (through
     `comic_spread`), pages through the `exlibrust:` scheme with the
     neighbouring ones loaded ahead, fit page / width / height, zoom (keys,
     Ctrl+wheel, pinch), pan (drag, arrows), go to page, page strip,
     bookmarks; the page read is saved as the library's `Position` (offset =
     page), the one the TUI resumes at. Keys: see `comicKey` (lib/keys.ts). -->
<script lang="ts">
  import { onMount, tick } from "svelte";

  import {
    type BookId,
    type Bookmark,
    type Spread,
    addBookmark,
    closeBook,
    comicSpread,
    openBook,
    pageUrl,
    removeBookmark,
    saveProgress,
  } from "../lib/api";
  import {
    FIT_NAMES,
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
  } from "../lib/comic";
  import { errorMessage } from "../lib/format";
  import { type ComicAction, comicKey } from "../lib/keys";
  import { Latest, debounce } from "../lib/latest";
  import { properties } from "../lib/style";
  import BookmarksPanel from "./BookmarksPanel.svelte";
  import PageStrip from "./PageStrip.svelte";

  let { id, onclose }: { id: BookId; onclose: () => void } = $props();

  const SETTINGS_KEY = "exlibrust.comic";
  /** Wheel turns are at least this far apart (ms). */
  const WHEEL_INTERVAL = 350;
  /** A press that moves less than this (pixels) is a click, not a drag. */
  const DRAG_THRESHOLD = 5;

  let settings = $state(readComicSettings(localStorage.getItem(SETTINGS_KEY)));
  let title = $state("");
  let pages = $state(0);
  let rightToLeft = $state(false);
  let spread = $state.raw<Spread | null>(null);
  let zoom = $state(100);
  let sizes: ReadonlyMap<number, [number, number]> = $state.raw(new Map());
  let failed: ReadonlySet<number> = $state.raw(new Set());
  let bookmarks: Bookmark[] = $state.raw([]);
  let showBookmarks = $state(false);
  let goTo = $state("");
  let status: { text: string; error: boolean } | null = $state(null);
  let closing = $state(false);
  let stage: HTMLDivElement | undefined = $state();
  let content: HTMLDivElement | undefined = $state();
  let goToInput: HTMLInputElement | undefined = $state();
  let viewWidth = $state(0);
  let viewHeight = $state(0);

  const spreads = new Latest();
  const shown = $derived(spread?.pages ?? []);
  const ordered = $derived(displayOrder(shown, rightToLeft));
  const ahead = $derived(spread ? neighbours(spread, settings.double, pages) : []);
  const size = $derived(
    spreadSize(
      ordered.map((page) => sizes.get(page) ?? null),
      { width: viewWidth, height: viewHeight },
      settings.fit,
      zoom,
    ),
  );

  $effect(() => {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(settings));
  });

  function report(text: string, error = false) {
    status = { text, error };
  }

  const failedWith = (failure: unknown) => report(errorMessage(failure), true);

  /** Shows the spread holding `page`, the view back at its start. */
  async function go(page: number) {
    const generation = spreads.next();
    try {
      const answer = await comicSpread(id, page, settings.double, generation);
      if (answer.value === null || !spreads.isCurrent(generation)) {
        return;
      }
      spread = answer.value;
      goTo = String((answer.value.pages[0] ?? 0) + 1);
      await tick();
      if (stage) {
        stage.scrollTop = 0;
        stage.scrollLeft = rightToLeft ? stage.scrollWidth : 0;
      }
      saveLater();
    } catch (failure) {
      failedWith(failure);
    }
  }

  function turn(step: 1 | -1) {
    const next = step > 0 ? spread?.next : spread?.previous;
    if (next === null || next === undefined) {
      report(step > 0 ? "Last page." : "First page.");
      return;
    }
    go(next);
  }

  /** Down / Up: scrolls the zoomed page, or turns at its edge (as the TUI). */
  function scroll(step: 1 | -1) {
    if (!stage) {
      return;
    }
    const atEnd =
      step > 0 ? stage.scrollTop + stage.clientHeight >= stage.scrollHeight - 1 : stage.scrollTop <= 0;
    if (atEnd) {
      turn(step);
    } else {
      stage.scrollBy({ top: step * stage.clientHeight * 0.8 });
    }
  }

  /** Sets the zoom, keeping the point at the centre of the view in place. */
  async function setZoom(next: number) {
    if (!stage || !content || next === zoom) {
      zoom = next;
      return;
    }
    const before = { width: content.scrollWidth, height: content.scrollHeight };
    const view = { width: stage.clientWidth, height: stage.clientHeight };
    const scroll = { left: stage.scrollLeft, top: stage.scrollTop };
    zoom = next;
    await tick();
    const after = { width: content.scrollWidth, height: content.scrollHeight };
    const target = scrollAfterZoom(scroll, view, before, after);
    stage.scrollLeft = target.left;
    stage.scrollTop = target.top;
  }

  const saving = { last: Promise.resolve() };
  const saveLater = debounce(() => {
    saving.last = saveProgress(id, { chapter: 0, offset: shown[0] ?? 0 }, withinComic(shown, pages)).catch(failedWith);
  }, 1000);

  /** Saves the place, closes the book, then calls `onclose`. */
  export async function close() {
    if (closing) {
      return;
    }
    closing = true;
    saveLater.cancel();
    await saving.last;
    await closeBook(id, { chapter: 0, offset: shown[0] ?? 0 }, withinComic(shown, pages)).catch(failedWith);
    onclose();
  }

  async function bookmark() {
    const page = shown[0] ?? 0;
    try {
      bookmarks = await addBookmark(id, { chapter: 0, offset: page }, pageLabel(page));
      report(`Bookmark added: ${pageLabel(page)}`);
    } catch (failure) {
      failedWith(failure);
    }
  }

  function goToTyped(event: SubmitEvent) {
    event.preventDefault();
    const page = parsePage(goTo, pages);
    if (page === null) {
      report(`Type a page number from 1 to ${pages}.`, true);
      return;
    }
    goToInput?.blur();
    go(page);
  }

  function loaded(page: number, event: Event) {
    const image = event.currentTarget as HTMLImageElement;
    if (!sizes.has(page) && image.naturalWidth > 0) {
      sizes = new Map(sizes).set(page, [image.naturalWidth, image.naturalHeight]);
    }
  }

  // --- Pointer: drag to pan, click the sides to turn, pinch to zoom --------

  const pointers = new Map<number, { x: number; y: number }>();
  let drag: { x: number; y: number; left: number; top: number; moved: boolean } | null = null;
  let pinch: { distance: number; zoom: number } | null = null;

  const distance = () => {
    const [first, second] = [...pointers.values()];
    return first && second ? Math.hypot(first.x - second.x, first.y - second.y) : 0;
  };

  function pressed(event: PointerEvent) {
    if (!stage || event.button !== 0 || (event.target as HTMLElement).closest("button, input")) {
      return;
    }
    pointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
    stage.setPointerCapture(event.pointerId);
    if (pointers.size === 2) {
      pinch = { distance: distance(), zoom };
      drag = null;
    } else {
      drag = { x: event.clientX, y: event.clientY, left: stage.scrollLeft, top: stage.scrollTop, moved: false };
    }
  }

  function moved(event: PointerEvent) {
    if (!pointers.has(event.pointerId) || !stage) {
      return;
    }
    pointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
    if (pinch && pinch.distance > 0) {
      setZoom(clampZoom((pinch.zoom * distance()) / pinch.distance));
    } else if (drag) {
      const dx = event.clientX - drag.x;
      const dy = event.clientY - drag.y;
      drag.moved ||= Math.hypot(dx, dy) >= DRAG_THRESHOLD;
      stage.scrollLeft = drag.left - dx;
      stage.scrollTop = drag.top - dy;
    }
  }

  function released(event: PointerEvent) {
    if (!pointers.delete(event.pointerId) || !stage) {
      return;
    }
    if (pointers.size < 2) {
      pinch = null;
    }
    if (drag && !drag.moved && pointers.size === 0) {
      // A click: the left or right third turns by the side it points to.
      const bounds = stage.getBoundingClientRect();
      const fraction = (event.clientX - bounds.left) / bounds.width;
      const side = fraction < 1 / 3 ? -1 : fraction > 2 / 3 ? 1 : 0;
      if (side !== 0) {
        turn((rightToLeft ? -side : side) as 1 | -1);
      }
    }
    drag = null;
  }

  let lastWheel = 0;
  function wheeled(event: WheelEvent) {
    if (!stage) {
      return;
    }
    if (event.ctrlKey || event.metaKey) {
      // Ctrl+wheel, and touchpad pinches reported as such, zoom.
      setZoom(clampZoom(zoom * (event.deltaY < 0 ? 1.1 : 1 / 1.1)));
      return;
    }
    const scrollable = stage.scrollHeight > stage.clientHeight + 1;
    if (!scrollable && Math.abs(event.deltaY) >= 1 && event.timeStamp - lastWheel >= WHEEL_INTERVAL) {
      lastWheel = event.timeStamp;
      turn(event.deltaY > 0 ? 1 : -1);
    }
  }

  function onkeydown(event: KeyboardEvent) {
    const target = event.target as HTMLElement | null;
    if (target?.closest("input, textarea, select")) {
      if (event.key === "Escape") {
        target.blur();
        event.preventDefault();
      }
      return;
    }
    if (target?.closest("button") && (event.key === " " || event.key === "Enter")) {
      return;
    }
    const action = comicKey(event, rightToLeft);
    if (action) {
      event.preventDefault();
      act(action);
    }
  }

  /** Does what a key or a toolbar button asks. */
  function act(action: ComicAction) {
    switch (action.kind) {
      case "turn":
        turn(action.step);
        break;
      case "scroll":
        scroll(action.step);
        break;
      case "edge":
        go(action.at === "first" ? 0 : pages - 1);
        break;
      case "go_to":
        goToInput?.focus();
        goToInput?.select();
        break;
      case "fit":
        settings = { ...settings, fit: nextFit(settings.fit) };
        zoom = 100;
        report(FIT_NAMES[settings.fit]);
        break;
      case "zoom":
        setZoom(zoomBy(zoom, action.steps));
        break;
      case "double":
        settings = { ...settings, double: !settings.double };
        report(settings.double ? "Double pages" : "Single page");
        go(shown[0] ?? 0);
        break;
      case "direction":
        rightToLeft = !rightToLeft;
        report(rightToLeft ? "Right to left (manga)" : "Left to right");
        break;
      case "strip":
        settings = { ...settings, strip: !settings.strip };
        break;
      case "bookmark":
        bookmark();
        break;
      case "bookmarks":
        showBookmarks = !showBookmarks;
        break;
      case "close":
        if (showBookmarks) {
          showBookmarks = false;
        } else {
          close();
        }
        break;
    }
  }

  onMount(async () => {
    try {
      const opened = await openBook(id);
      title = opened.title;
      bookmarks = opened.bookmarks;
      if (opened.content.kind !== "comic") {
        report("This reader opens comics.", true);
        return;
      }
      pages = opened.content.pages;
      rightToLeft = opened.content.right_to_left;
      const saved = opened.progress?.position.offset ?? 0;
      await go(saved < pages ? saved : 0);
    } catch (failure) {
      failedWith(failure);
    }
  });
</script>

<svelte:window {onkeydown} />

<div class="comic">
  <header class="toolbar">
    <button type="button" title="Back to the library (Escape)" disabled={closing} onclick={close}>← Library</button>
    <strong class="title" title={title}>{title}</strong>
    <form class="go-to" onsubmit={goToTyped}>
      <label>
        <span class="muted">Page</span>
        <input type="text" inputmode="numeric" aria-label="Go to page (Ctrl+G)" bind:this={goToInput} bind:value={goTo} />
      </label>
      <span class="muted">/ {pages}</span>
    </form>
    <button type="button" title="Fit (F)" onclick={() => act({ kind: "fit" })}>
      {FIT_NAMES[settings.fit]}
    </button>
    <button type="button" title="Zoom out (-)" disabled={zoom <= 100} onclick={() => setZoom(zoomBy(zoom, -1))}>−</button>
    <button type="button" title="Back to 100 % (0)" onclick={() => setZoom(zoomBy(zoom, 0))}>{zoom} %</button>
    <button type="button" title="Zoom in (+)" disabled={zoom >= 400} onclick={() => setZoom(zoomBy(zoom, 1))}>+</button>
    <button
      type="button"
      title="Double pages (D)"
      aria-pressed={settings.double}
      onclick={() => act({ kind: "double" })}>Double</button
    >
    <button type="button" title="Reading direction (R)" aria-pressed={rightToLeft} onclick={() => act({ kind: "direction" })}
      >Manga</button
    >
    <button type="button" title="Page strip (T)" aria-pressed={settings.strip} onclick={() => act({ kind: "strip" })}
      >Pages</button
    >
    <button type="button" title="Bookmarks (Ctrl+B)" aria-pressed={showBookmarks} onclick={() => act({ kind: "bookmarks" })}>Bookmarks</button>
  </header>

  <div class={["body", showBookmarks && "with-panel"]}>
    <div
      class="stage"
      role="presentation"
      bind:this={stage}
      bind:clientWidth={viewWidth}
      bind:clientHeight={viewHeight}
      onpointerdown={pressed}
      onpointermove={moved}
      onpointerup={released}
      onpointercancel={released}
      onwheel={wheeled}
    >
      <div class="spread" bind:this={content} {@attach properties({ "--height": `${size.height}px` })}>
        {#each [...ordered, ...ahead] as page (page)}
          {const index = $derived(ordered.indexOf(page))}
          {#if failed.has(page) && index >= 0}
            <div class="broken muted" {@attach properties({ "--width": `${size.widths[index] ?? 0}px` })}>
              {pageLabel(page)} cannot be shown.
            </div>
          {:else}
            <img
              class={{ ahead: index < 0 }}
              src={pageUrl(id, page)}
              alt={pageLabel(page)}
              draggable="false"
              {@attach properties({ "--width": `${size.widths[Math.max(index, 0)] ?? 0}px` })}
              onload={(event) => loaded(page, event)}
              onerror={() => (failed = new Set(failed).add(page))}
            />
          {/if}
        {/each}
      </div>
    </div>
    {#if showBookmarks}
      <aside class="panel" aria-label="Bookmarks">
        <BookmarksPanel
          {bookmarks}
          onadd={bookmark}
          onpick={(mark) => go(mark.position.offset)}
          onremove={(mark) => removeBookmark(id, mark.id).then((left) => (bookmarks = left)).catch(failedWith)}
        />
      </aside>
    {/if}
  </div>

  {#if settings.strip && pages > 0}
    <PageStrip {id} {pages} {shown} onpick={go} />
  {/if}

  {#if status}
    <footer class="status">
      <span class={{ error: status.error }}>{status.text}</span>
      <button type="button" class="dismiss" aria-label="Dismiss" onclick={() => (status = null)}>×</button>
    </footer>
  {/if}
</div>

<style>
  .comic {
    display: grid;
    grid-template-rows: auto 1fr auto auto;
    height: 100%;
  }

  .toolbar {
    display: flex;
    gap: 0.4rem;
    align-items: center;
    padding: 0.5rem 0.8rem;
    border-bottom: 1px solid var(--border);
    background: var(--panel);
  }

  .title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .go-to {
    display: flex;
    align-items: center;
    gap: 0.3rem;
  }

  .go-to label {
    display: flex;
    align-items: center;
    gap: 0.3rem;
  }

  .go-to input {
    width: 3.5rem;
    text-align: right;
  }

  button[aria-pressed="true"] {
    border-color: var(--accent);
    color: var(--accent);
  }

  .body {
    display: grid;
    grid-template-columns: 1fr;
    min-height: 0;
  }

  .body.with-panel {
    grid-template-columns: 1fr minmax(14rem, 20rem);
  }

  .stage {
    display: flex;
    overflow: auto;
    min-width: 0;
    background: #000;
    cursor: grab;
    touch-action: none;
    user-select: none;
  }

  .spread {
    display: flex;
    margin: auto;
  }

  .spread img,
  .broken {
    display: block;
    width: var(--width);
    height: var(--height);
    object-fit: contain;
  }

  /* Pages loaded ahead: in the document (so they load and stay decoded),
     out of sight and out of the layout. */
  .spread img.ahead {
    position: absolute;
    width: 1px;
    height: 1px;
    opacity: 0;
    pointer-events: none;
  }

  .broken {
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--panel);
  }

  .panel {
    overflow-y: auto;
    padding: 0.8rem;
    border-left: 1px solid var(--border);
    background: var(--panel);
  }

  .status {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 0.25rem 0.8rem;
    border-top: 1px solid var(--border);
    background: var(--panel);
    font-size: 0.85rem;
  }

  .dismiss {
    border: none;
    background: none;
  }
</style>
