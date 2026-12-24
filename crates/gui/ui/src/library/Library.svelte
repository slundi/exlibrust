<!-- Library screen: toolbar (search as you type, sort, view, actions), cover
     grid or table, detail pane, status line; dialogs for import, edits,
     renames, write back, removal, online metadata, sends, e-readers and
     duplicates, settings. Desktop keys: arrows / Home / End /
     PageUp / PageDown move, Shift extends, Space toggles, Ctrl+A selects
     all, F2 edits, Delete removes, Ctrl+F or / searches, Ctrl+I imports,
     Ctrl+M fetches metadata online. -->
<script lang="ts">
  import { onMount } from "svelte";

  import {
    type BookDetail,
    type BookId,
    type BookSummary,
    type DuplicateGroup,
    type ImportProgress,
    type LibraryInfo,
    type SortKey,
    bookDetail,
    books,
    checkFiles,
    openUrl,
    syncFolder,
    watchDrops,
  } from "../lib/api";
  import { fetchSummary } from "../lib/fetch";
  import { errorMessage, plural, titleOf } from "../lib/format";
  import { libraryKey } from "../lib/keys";
  import { Latest, debounce } from "../lib/latest";
  import {
    EMPTY,
    type Modifiers,
    type Selection,
    click,
    cursorIndex,
    inOrder,
    moveTo,
    retain,
    selectAll,
    toggleCursor,
  } from "../lib/selection";
  import BookTable from "./BookTable.svelte";
  import BulkForm from "./BulkForm.svelte";
  import CoverGrid from "./CoverGrid.svelte";
  import DetailPane from "./DetailPane.svelte";
  import DevicePanel from "./DevicePanel.svelte";
  import DuplicatesDialog from "./DuplicatesDialog.svelte";
  import EditForm from "./EditForm.svelte";
  import FetchDialog from "./FetchDialog.svelte";
  import FetchManyDialog from "./FetchManyDialog.svelte";
  import ImportDialog from "./ImportDialog.svelte";
  import RemoveDialog from "./RemoveDialog.svelte";
  import RenameDialog from "./RenameDialog.svelte";
  import SendDialog from "./SendDialog.svelte";
  import SettingsDialog from "./SettingsDialog.svelte";
  import WriteDialog from "./WriteDialog.svelte";

  let {
    info,
    active = true,
    onopen,
    onreload,
  }: {
    info: LibraryInfo;
    /** The settings after a reload of the configuration. */
    onreload: (info: LibraryInfo) => void;
    /** Shown (not behind the reader): keys and drops are handled. */
    active?: boolean;
    /** Opens a book in the reader. */
    onopen: (book: BookSummary) => void;
  } = $props();

  type View = "grid" | "table";
  type Dialog =
    | { kind: "import" }
    | { kind: "edit"; id: BookId }
    | { kind: "bulk"; ids: BookId[] }
    | { kind: "rename"; ids: BookId[] }
    | { kind: "write"; ids: BookId[] }
    | { kind: "fetch"; id: BookId; title: string }
    | { kind: "fetch_many"; ids: BookId[] }
    | { kind: "send"; id: BookId; title: string }
    | { kind: "devices" }
    | { kind: "duplicates" }
    | { kind: "settings" }
    | { kind: "remove"; ids: BookId[] };

  const VIEW_KEY = "exlibrust.view";
  const SORTS: { key: SortKey; label: string }[] = [
    { key: "title", label: "Title" },
    { key: "author", label: "Author" },
    { key: "series", label: "Series" },
    { key: "added", label: "Date added" },
  ];

  let search = $state("");
  let sort: SortKey = $state("title");
  let descending = $state(false);
  let view: View = $state(localStorage.getItem(VIEW_KEY) === "table" ? "table" : "grid");
  let list: BookSummary[] = $state.raw([]);
  let selection: Selection = $state.raw(EMPTY);
  let detail: BookDetail | null = $state(null);
  let coverVersion = $state(0);
  let columns = $state(1);
  let pageRows = $state(1);
  let dialog: Dialog | null = $state(null);
  let importPaths: string[] = $state([]);
  let dragging = $state(false);
  let job: string | null = $state(null);
  let status: { text: string; error: boolean } | null = $state(null);
  let searchInput: HTMLInputElement | undefined = $state();
  /** Groups of the last duplicate scan, kept for the next opening. */
  let duplicates = $state.raw<DuplicateGroup[] | null>(null);

  const ids = $derived(list.map((book) => book.id));
  const cursor = $derived(cursorIndex(selection, ids));
  const targets = $derived(inOrder(selection, ids));
  const listing = new Latest();
  const details = new Latest();

  function report(text: string, error = false) {
    status = { text, error };
  }

  async function reload() {
    const generation = listing.next();
    try {
      const answer = await books({ search: search.trim() || null, sort, descending }, generation);
      if (answer.value === null || !listing.isCurrent(generation)) {
        return;
      }
      list = answer.value;
      selection = retain(selection, ids);
    } catch (failure) {
      report(errorMessage(failure), true);
    }
  }

  const searchLater = debounce(reload, 150);

  async function showDetail(id: BookId | null) {
    const generation = details.next();
    if (id === null) {
      detail = null;
      return;
    }
    try {
      const loaded = await bookDetail(id);
      if (details.isCurrent(generation)) {
        detail = loaded;
      }
    } catch (failure) {
      report(errorMessage(failure), true);
    }
  }

  $effect(() => {
    showDetail(selection.cursor);
  });

  function setSort(key: SortKey) {
    descending = key === sort ? !descending : false;
    sort = key;
    reload();
  }

  function setView(next: View) {
    view = next;
    localStorage.setItem(VIEW_KEY, next);
  }

  function pick(index: number, modifiers: Modifiers) {
    selection = click(selection, ids, index, modifiers);
  }

  /** Offers `paths` for import (files given to the application). */
  export function importFiles(paths: string[]) {
    openImport(paths);
  }

  function openImport(paths: string[] = []) {
    importPaths = [...new Set([...importPaths, ...paths])];
    dialog = { kind: "import" };
  }

  function edit() {
    if (targets.length === 1 && targets[0] !== undefined) {
      dialog = { kind: "edit", id: targets[0] };
    } else if (targets.length > 1) {
      dialog = { kind: "bulk", ids: targets };
    }
  }

  /** Fetches metadata online for the selected books. */
  function fetchMetadata() {
    if (!info.online) {
      report("Online metadata is unavailable (see the log).", true);
      return;
    }
    const book = targets.length === 1 ? list.find((summary) => summary.id === targets[0]) : undefined;
    if (book) {
      dialog = { kind: "fetch", id: book.id, title: titleOf(book) };
    } else if (targets.length > 1) {
      dialog = { kind: "fetch_many", ids: targets };
    }
  }

  /** Sends the selected book to an e-reader. */
  function send() {
    const book = targets.length === 1 ? list.find((summary) => summary.id === targets[0]) : undefined;
    if (book) {
      dialog = { kind: "send", id: book.id, title: titleOf(book) };
    }
  }

  /** A dialog closed: reload what it may have changed. */
  async function closed(text: string | null, changed: boolean, error = false) {
    dialog = null;
    if (text) {
      report(text, error);
    }
    if (changed) {
      await reload();
      await showDetail(selection.cursor);
    }
  }

  async function runJob(label: string, work: () => Promise<string>) {
    if (job) {
      return;
    }
    job = label;
    try {
      report(await work());
      coverVersion += 1;
      await reload();
      await showDetail(selection.cursor);
    } catch (failure) {
      report(errorMessage(failure), true);
    } finally {
      job = null;
    }
  }

  function syncLabel(progress: ImportProgress): string {
    return progress.total > 0
      ? `Syncing the folder: ${progress.stage} ${progress.done} / ${progress.total}`
      : "Syncing the folder…";
  }

  function check() {
    runJob("Checking files…", async () => {
      const checked = await checkFiles();
      return `${plural(checked.missing.length, "file")} missing, ${checked.restored.length} found again.`;
    });
  }

  /** Opens the book at `index` in the reader. */
  function open(index: number) {
    const book = list[index];
    if (book) {
      onopen(book);
    }
  }

  function onkeydown(event: KeyboardEvent) {
    if (!active || dialog) {
      return;
    }
    const target = event.target as HTMLElement | null;
    if (target?.closest("input, textarea, select")) {
      if (event.key === "Escape" || (event.key === "ArrowDown" && target === searchInput)) {
        searchInput?.blur();
        event.preventDefault();
      }
      return;
    }
    const action = libraryKey(event, { count: ids.length, cursor, columns: view === "grid" ? columns : 1, pageRows });
    if (!action) {
      return;
    }
    event.preventDefault();
    switch (action.kind) {
      case "move":
        selection = moveTo(selection, ids, action.index, action.extend);
        break;
      case "toggle":
        selection = toggleCursor(selection, ids);
        break;
      case "select_all":
        selection = selectAll(selection, ids);
        break;
      case "clear":
        selection = { ...selection, selected: new Set() };
        break;
      case "edit":
        edit();
        break;
      case "remove":
        if (targets.length > 0) {
          dialog = { kind: "remove", ids: targets };
        }
        break;
      case "search":
        searchInput?.focus();
        searchInput?.select();
        break;
      case "import":
        openImport();
        break;
      case "open":
        open(cursor);
        break;
      case "fetch":
        fetchMetadata();
        break;
    }
  }

  onMount(() => {
    reload();
    watchDrops((event) => {
      if (!active) {
        return;
      }
      dragging = event.kind === "enter";
      if (event.kind === "drop" && event.paths.length > 0) {
        openImport(event.paths);
      }
    }).catch((failure: unknown) => report(errorMessage(failure), true));
    if (info.sync_on_start) {
      runJob("Syncing the folder…", async () => {
        const synced = await syncFolder((progress) => (job = syncLabel(progress)));
        return `Folder synced: ${plural(synced.import.added.length, "book")} added, ${synced.missing.length} missing, ${synced.relinked.length} moved.`;
      });
    }
  });
</script>

<svelte:window {onkeydown} />

<div class={["library", !active && "hidden"]}>
  <header class="toolbar">
    <input
      class="search"
      type="search"
      placeholder="Search (Ctrl+F)"
      aria-label="Search"
      bind:this={searchInput}
      bind:value={search}
      oninput={searchLater}
    />
    <select aria-label="Sort by" value={sort} onchange={(event) => setSort(event.currentTarget.value as SortKey)}>
      {#each SORTS as option (option.key)}
        <option value={option.key}>{option.label}</option>
      {/each}
    </select>
    <button type="button" title="Reverse the order" aria-pressed={descending} onclick={() => setSort(sort)}>
      {descending ? "▼" : "▲"}
    </button>
    <div class="group" role="group" aria-label="View">
      <button type="button" aria-pressed={view === "grid"} onclick={() => setView("grid")}>Covers</button>
      <button type="button" aria-pressed={view === "table"} onclick={() => setView("table")}>Table</button>
    </div>
    <span class="spacer"></span>
    <button type="button" title="Import (Ctrl+I)" onclick={() => openImport()}>Import</button>
    <button type="button" title="Edit (F2)" disabled={targets.length === 0} onclick={edit}>Edit</button>
    <button type="button" disabled={targets.length === 0} onclick={() => (dialog = { kind: "rename", ids: targets })}>Rename</button>
    <button
      type="button"
      title={info.online ? "Fetch metadata online (Ctrl+M)" : "Online metadata is unavailable (see the log)"}
      disabled={targets.length === 0 || !info.online}
      onclick={fetchMetadata}>Fetch</button
    >
    <button
      type="button"
      title="Write the metadata into the EPUB files"
      disabled={targets.length === 0}
      onclick={() => (dialog = { kind: "write", ids: targets })}>Write</button
    >
    <button type="button" title="Remove (Delete)" disabled={targets.length === 0} onclick={() => (dialog = { kind: "remove", ids: targets })}
      >Remove</button
    >
    <button type="button" title="Send to an e-reader" disabled={targets.length !== 1} onclick={send}>Send</button>
    <button type="button" title="Books on the e-readers" onclick={() => (dialog = { kind: "devices" })}>E-readers</button>
    <button type="button" title="Find duplicate books" onclick={() => (dialog = { kind: "duplicates" })}>Duplicates</button>
    <button type="button" title="Look for missing files" disabled={job !== null} onclick={check}>Check files</button>
    <button type="button" title="The configuration file" onclick={() => (dialog = { kind: "settings" })}>Settings</button>
  </header>

  <main class="content">
    <section class="books">
      {#if view === "grid"}
        <CoverGrid books={list} selected={selection.selected} {cursor} {coverVersion} onpick={pick} onopen={open} bind:columns bind:pageRows />
      {:else}
        <BookTable books={list} selected={selection.selected} {cursor} {sort} {descending} onpick={pick} onopen={open} onsort={setSort} bind:pageRows />
      {/if}
      {#if list.length === 0}
        <p class="empty muted">
          {search.trim() ? "No book matches the search." : "The library is empty: import books or drop them here."}
        </p>
      {/if}
    </section>
    <DetailPane
      {detail}
      {coverVersion}
      selectedCount={selection.selected.size}
      onlink={(url) => openUrl(url).catch((failure: unknown) => report(errorMessage(failure), true))}
    />
  </main>

  <footer class="status">
    <span>{plural(list.length, "book")}{selection.selected.size > 0 ? ` · ${selection.selected.size} selected` : ""}</span>
    {#if job}
      <span class="muted">{job}</span>
    {:else if status}
      <span class={{ error: status.error }}>{status.text}</span>
    {/if}
  </footer>

  {#if dragging}
    <div class="drop" aria-hidden="true"><p>Drop to import</p></div>
  {/if}
</div>

{#if dialog?.kind === "import"}
  <ImportDialog
    mode={info.mode}
    bind:paths={importPaths}
    onclose={(imported) => {
      importPaths = [];
      coverVersion += imported ? 1 : 0;
      closed(null, imported);
    }}
  />
{:else if dialog?.kind === "edit"}
  <EditForm id={dialog.id} onclose={(saved) => closed(saved ? `Saved “${titleOf(saved.metadata)}”.` : null, saved !== null)} />
{:else if dialog?.kind === "bulk"}
  <BulkForm
    ids={dialog.ids}
    onclose={(edited) =>
      closed(
        edited ? `${plural(edited.changed.length, "book")} changed, ${plural(edited.renamed.length, "file")} renamed.` : null,
        edited !== null,
      )}
  />
{:else if dialog?.kind === "rename"}
  <RenameDialog ids={dialog.ids} onclose={(renamed) => closed(renamed ? `${plural(renamed, "file")} renamed.` : null, renamed > 0)} />
{:else if dialog?.kind === "fetch"}
  <FetchDialog
    id={dialog.id}
    title={dialog.title}
    offline={info.offline}
    onclose={(notice, changed) => {
      coverVersion += changed ? 1 : 0;
      closed(notice?.text ?? null, changed, notice?.error);
    }}
  />
{:else if dialog?.kind === "fetch_many"}
  <FetchManyDialog
    ids={dialog.ids}
    offline={info.offline}
    onclose={(done) => {
      if (!done) {
        closed(null, false);
        return;
      }
      const { counts, write } = done;
      coverVersion += counts.covers > 0 ? 1 : 0;
      closed(fetchSummary(counts).join(", "), counts.updated.length > 0, counts.failed > 0);
      if (write) {
        dialog = { kind: "write", ids: counts.updated };
      }
    }}
  />
{:else if dialog?.kind === "send"}
  <SendDialog id={dialog.id} title={dialog.title} onclose={(notice) => closed(notice?.text ?? null, false, notice?.error)} />
{:else if dialog?.kind === "devices"}
  <DevicePanel onclose={() => closed(null, false)} />
{:else if dialog?.kind === "duplicates"}
  <DuplicatesDialog
    bind:groups={duplicates}
    root={info.root}
    onclose={(changed) => {
      coverVersion += changed ? 1 : 0;
      closed(null, changed);
    }}
  />
{:else if dialog?.kind === "settings"}
  <SettingsDialog {onreload} onclose={() => closed(null, false)} />
{:else if dialog?.kind === "write"}
  <WriteDialog ids={dialog.ids} onclose={() => closed(null, true)} />
{:else if dialog?.kind === "remove"}
  {const removing = $derived(new Set(dialog.ids))}
  <RemoveDialog
    ids={dialog.ids}
    titles={list.filter((book) => removing.has(book.id)).map(titleOf)}
    mode={info.mode}
    onclose={(removed) => closed(removed ? `${plural(removed, "book")} removed.` : null, removed > 0)}
  />
{/if}

<style>
  .library.hidden {
    display: none;
  }

  .library {
    position: relative;
    display: grid;
    grid-template-rows: auto 1fr auto;
    height: 100%;
  }

  .toolbar {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    align-items: center;
    padding: 0.5rem 0.8rem;
    border-bottom: 1px solid var(--border);
    background: var(--panel);
  }

  .search {
    width: 16rem;
  }

  .group {
    display: flex;
  }

  .group button {
    border-radius: 0;
  }

  .group button:first-child {
    border-radius: 4px 0 0 4px;
  }

  .group button:last-child {
    border-radius: 0 4px 4px 0;
  }

  button[aria-pressed="true"] {
    border-color: var(--accent);
    color: var(--accent);
  }

  .spacer {
    flex: 1;
  }

  .content {
    display: grid;
    grid-template-columns: 1fr minmax(16rem, 22rem);
    min-height: 0;
  }

  .books {
    position: relative;
    min-width: 0;
    min-height: 0;
  }

  .empty {
    position: absolute;
    inset: 40% 0 auto;
    text-align: center;
  }

  .status {
    display: flex;
    gap: 1.5rem;
    padding: 0.25rem 0.8rem;
    border-top: 1px solid var(--border);
    background: var(--panel);
    font-size: 0.85rem;
  }

  .drop {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    background: rgb(0 0 0 / 35%);
    border: 3px dashed var(--accent);
    pointer-events: none;
  }

  .drop p {
    padding: 1rem 2rem;
    border-radius: 6px;
    background: var(--bg);
    font-size: 1.2rem;
  }
</style>
