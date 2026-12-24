<!-- EPUB reader: chapters from core `Document`s (never the book's HTML),
     pages or scrolling, table of contents, search with highlighted matches,
     bookmarks, links inside the book (with back) or to the web. The place
     read is saved as the library's `Position` (chapter, block), the one the
     TUI resumes at. Keys: see `readerKey` (lib/keys.ts). -->
<script lang="ts">
  import { onMount, tick, untrack } from "svelte";

  import {
    type BookId,
    type Bookmark,
    type Chapter,
    type Document,
    type LibraryInfo,
    type Position,
    type SearchHit,
    type TocEntry,
    addBookmark,
    chapterMatches,
    closeBook,
    epubUrl,
    followLink,
    openBook,
    openUrl,
    readChapter,
    removeBookmark,
    saveProgress,
    searchBook,
  } from "../lib/api";
  import { errorMessage } from "../lib/format";
  import type { Range } from "../lib/highlight";
  import { readerKey } from "../lib/keys";
  import { Latest, debounce } from "../lib/latest";
  import {
    FONT_SIZES,
    type ChapterTarget as Target,
    bookmarkLabel,
    changeFont,
    chapterTitle,
    defaultSettings,
    pushHistory,
    readSettings,
    turn,
  } from "../lib/reader";
  import BookmarksPanel from "./BookmarksPanel.svelte";
  import ChapterView from "./ChapterView.svelte";
  import ContentsPanel from "./ContentsPanel.svelte";
  import DisplayPanel from "./DisplayPanel.svelte";
  import SearchPanel from "./SearchPanel.svelte";

  let { id, config, onclose }: { id: BookId; config: LibraryInfo["reader"]; onclose: () => void } = $props();

  type Panel = "contents" | "search" | "bookmarks" | "display";
  /** A place in a chapter, or an element id resolved once the chapter is read. */
  type Place = Target | { fragment: string };

  const SETTINGS_KEY = "exlibrust.reader";
  const PANELS: { panel: Panel; label: string; title: string }[] = [
    { panel: "contents", label: "Contents", title: "Table of contents (T)" },
    { panel: "search", label: "Search", title: "Search the book (Ctrl+F)" },
    { panel: "bookmarks", label: "Bookmarks", title: "Bookmarks (Ctrl+B)" },
    { panel: "display", label: "Aa", title: "Text size, width, layout" },
  ];

  const defaults = $derived(defaultSettings(config));
  // The stored settings are read once, when the reader opens.
  let settings = $state(readSettings(untrack(() => defaults), localStorage.getItem(SETTINGS_KEY)));
  let title = $state("");
  let chapters: Chapter[] = $state.raw([]);
  let toc: TocEntry[] = $state.raw([]);
  let chapter = $state(0);
  let document: Document | null = $state.raw(null);
  let bookmarks: Bookmark[] = $state.raw([]);
  let history: Position[] = $state.raw([]);
  let panel: Panel | null = $state(null);
  let query = $state("");
  let hits: SearchHit[] = $state.raw([]);
  let hit = $state(-1);
  let searching = $state(false);
  let marks: ReadonlyMap<number, readonly Range[]> = $state.raw(new Map());
  let status: { text: string; error: boolean } | null = $state(null);
  let closing = $state(false);
  let view: ChapterView | undefined = $state();

  const loads = new Latest();
  const searches = new Latest();
  const markings = new Latest();
  const currentHit = $derived(hits[hit]?.chapter === chapter ? (hits[hit]?.block ?? null) : null);
  const titleOf = (index: number) => chapterTitle(chapters, toc, index);

  $effect(() => {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(settings));
  });

  function report(text: string, error = false) {
    status = { text, error };
  }

  const failed = (failure: unknown) => report(errorMessage(failure), true);

  /** Shows `place` of chapter `index`, reading the chapter when needed. */
  async function go(index: number, place: Place) {
    const generation = loads.next();
    if (index !== chapter || document === null) {
      try {
        const loaded = await readChapter(id, index);
        if (!loads.isCurrent(generation)) {
          return;
        }
        chapter = index;
        document = loaded;
        refreshMarks();
      } catch (failure) {
        failed(failure);
        return;
      }
    }
    await tick();
    const target: Target =
      typeof place === "object" && "fragment" in place ? { block: document?.anchors[place.fragment] ?? 0 } : place;
    await view?.show(target);
  }

  /** The place read now. */
  function here(): { position: Position; within: number } {
    const place = view?.place() ?? { block: 0, within: 0 };
    return { position: { chapter, offset: place.block }, within: place.within };
  }

  /** The last progress save: the close waits for it, so it cannot land after the close's own save. */
  let saving: Promise<void> = Promise.resolve();

  const saveLater = debounce(() => {
    const { position, within } = here();
    saving = saveProgress(id, position, within).catch(failed);
  }, 1000);

  /** Saves the place, closes the book, then calls `onclose`. */
  export async function close() {
    if (closing) {
      return;
    }
    closing = true;
    saveLater.cancel();
    const { position, within } = here();
    await saving;
    await closeBook(id, position, within).catch(failed);
    onclose();
  }

  function edge(step: 1 | -1) {
    // The view turned past its first or last page: only a chapter change is left.
    const next = turn(0, 1, chapter, chapters.length, step);
    if (next?.kind === "chapter") {
      go(next.chapter, next.at);
    }
  }

  async function link(href: string) {
    try {
      const target = await followLink(id, chapter, href);
      if (target.kind === "chapter") {
        history = pushHistory(history, here().position);
        await go(target.index, target.fragment ? { fragment: target.fragment } : "start");
      } else if (target.kind === "web") {
        await openUrl(target.url);
      } else {
        report("This link leads nowhere in the book.");
      }
    } catch (failure) {
      failed(failure);
    }
  }

  function back() {
    const previous = history.at(-1);
    if (previous) {
      history = history.slice(0, -1);
      go(previous.chapter, { block: previous.offset });
    }
  }

  async function refreshMarks() {
    const generation = markings.next();
    const text = query.trim();
    if (!text) {
      marks = new Map();
      return;
    }
    try {
      const found = await chapterMatches(id, chapter, text);
      if (markings.isCurrent(generation)) {
        marks = new Map(found.map((matches) => [matches.block, matches.ranges]));
      }
    } catch (failure) {
      failed(failure);
    }
  }

  const search = debounce(async (text: string) => {
    const generation = searches.next();
    refreshMarks();
    if (!text.trim()) {
      hits = [];
      hit = -1;
      searching = false;
      return;
    }
    searching = true;
    try {
      const answer = await searchBook(id, text, generation);
      if (answer.value !== null && searches.isCurrent(generation)) {
        hits = answer.value;
        hit = -1;
        searching = false;
      }
    } catch (failure) {
      searching = false;
      failed(failure);
    }
  }, 250);

  function pickHit(index: number) {
    const found = hits[index];
    if (found) {
      hit = index;
      go(found.chapter, { block: found.block });
    }
  }

  async function bookmark() {
    const { position } = here();
    const label = bookmarkLabel(document?.blocks[position.offset], titleOf(chapter));
    try {
      bookmarks = await addBookmark(id, position, label);
      report(`Bookmark added: ${label}`);
    } catch (failure) {
      failed(failure);
    }
  }

  function toggle(next: Panel) {
    panel = panel === next ? null : next;
  }

  function onkeydown(event: KeyboardEvent) {
    const target = event.target as HTMLElement | null;
    const typing = Boolean(target?.closest("input, textarea, select"));
    if (typing && event.key !== "Escape") {
      return;
    }
    if (target?.closest("button") && (event.key === " " || event.key === "Enter")) {
      return;
    }
    const action = readerKey(event, settings.mode);
    if (!action) {
      return;
    }
    event.preventDefault();
    switch (action.kind) {
      case "turn":
        view?.turn(action.step);
        break;
      case "chapter": {
        const next = chapter + action.step;
        if (next >= 0 && next < chapters.length) {
          go(next, "start");
        }
        break;
      }
      case "edge":
        view?.show(action.at);
        break;
      case "back":
        back();
        break;
      case "font":
        settings = action.steps === 0 ? { ...settings, fontSize: FONT_SIZES.initial } : changeFont(settings, action.steps);
        break;
      case "panel":
        panel = action.panel;
        break;
      case "bookmark":
        bookmark();
        break;
      case "close":
        if (panel) {
          panel = null;
          target?.blur();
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
      if (opened.content.kind !== "epub") {
        report("This reader opens EPUB books.", true);
        return;
      }
      chapters = opened.content.chapters;
      toc = opened.content.toc;
      const position = opened.progress?.position;
      await go(position?.chapter ?? 0, position ? { block: position.offset } : "start");
    } catch (failure) {
      failed(failure);
    }
  });
</script>

<svelte:window {onkeydown} />

<div class="reader">
  <header class="toolbar">
    <button type="button" title="Back to the library (Escape)" disabled={closing} onclick={close}>← Library</button>
    <div class="titles">
      <strong title={title}>{title}</strong>
      {#if chapters.length > 0}
        <span class="muted">{titleOf(chapter)} · {chapter + 1} / {chapters.length}</span>
      {/if}
    </div>
    <button type="button" title="Back to where the link was (Alt+Left)" disabled={history.length === 0} onclick={back}>Back</button>
    {#each PANELS as entry (entry.panel)}
      <button type="button" title={entry.title} aria-pressed={panel === entry.panel} onclick={() => toggle(entry.panel)}>{entry.label}</button>
    {/each}
  </header>

  <div class={["body", panel && "with-panel"]}>
    <main class="page">
      {#if document}
        <ChapterView
          bind:this={view}
          {document}
          {settings}
          image={(href) => (href.startsWith("/") ? epubUrl(id, href) : null)}
          onlink={link}
          {marks}
          current={currentHit}
          onedge={edge}
          onmoved={saveLater}
        />
      {:else if !status?.error}
        <p class="muted loading">Opening…</p>
      {/if}
    </main>
    {#if panel}
      <aside class="panel" aria-label={PANELS.find((entry) => entry.panel === panel)?.label}>
        {#if panel === "contents"}
          <ContentsPanel
            {toc}
            {chapter}
            onpick={(index, fragment) => {
              history = pushHistory(history, here().position);
              go(index, fragment ? { fragment } : "start");
            }}
          />
        {:else if panel === "search"}
          <SearchPanel bind:query {hits} selected={hit} {searching} {titleOf} onsearch={search} onpick={pickHit} />
        {:else if panel === "bookmarks"}
          <BookmarksPanel
            {bookmarks}
            where={(position) => titleOf(position.chapter)}
            onadd={bookmark}
            onpick={(mark) => go(mark.position.chapter, { block: mark.position.offset })}
            onremove={(mark) => removeBookmark(id, mark.id).then((left) => (bookmarks = left)).catch(failed)}
          />
        {:else}
          <DisplayPanel bind:settings {defaults} />
        {/if}
      </aside>
    {/if}
  </div>

  {#if status}
    <footer class="status">
      <span class={{ error: status.error }}>{status.text}</span>
      <button type="button" class="dismiss" aria-label="Dismiss" onclick={() => (status = null)}>×</button>
    </footer>
  {/if}
</div>

<style>
  .reader {
    display: grid;
    grid-template-rows: auto 1fr auto;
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

  .titles {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    line-height: 1.2;
  }

  .titles > * {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .titles span {
    font-size: 0.8rem;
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
    grid-template-columns: 1fr minmax(16rem, 22rem);
  }

  .page {
    position: relative;
    min-width: 0;
    min-height: 0;
  }

  .loading {
    text-align: center;
    margin-top: 30vh;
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
