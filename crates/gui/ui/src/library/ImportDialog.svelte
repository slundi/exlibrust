<!-- Import dialog: files and folders from the pickers or dropped on the
     window, an in-place option (managed libraries), progress, then the
     report (imported, duplicates, failures). -->
<script lang="ts">
  import Modal from "../common/Modal.svelte";
  import {
    type ImportProgress,
    type Imported,
    type LibraryMode,
    importBooks,
    pickImportPaths,
  } from "../lib/api";
  import { errorMessage, plural } from "../lib/format";

  let {
    mode,
    paths = $bindable(),
    onclose,
  }: {
    mode: LibraryMode;
    paths: string[];
    /** `imported`: books were added. */
    onclose: (imported: boolean) => void;
  } = $props();

  const REASONS = {
    same_file: "same file",
    same_isbn: "same ISBN",
    same_title_and_author: "same title and author",
  };

  let inPlace = $state(false);
  let progress: ImportProgress | null = $state(null);
  let report: Imported | null = $state(null);
  let error: string | null = $state(null);
  const busy = $derived(progress !== null && report === null && error === null);

  async function pick(kind: "files" | "folders") {
    try {
      const picked = await pickImportPaths(kind);
      paths = [...new Set([...paths, ...picked])];
    } catch (failure) {
      error = errorMessage(failure);
    }
  }

  async function start() {
    error = null;
    progress = { stage: "scanning", done: 0, total: 0 };
    try {
      report = await importBooks(paths, inPlace, (update) => (progress = update));
    } catch (failure) {
      error = errorMessage(failure);
    }
  }

  function close() {
    onclose((report?.added.length ?? 0) > 0);
  }
</script>

<Modal title="Import books" {busy} wide onclose={close}>
  {#if report}
    <p class="success">{plural(report.added.length, "book")} imported.</p>
    {#if report.duplicates.length > 0}
      <h3>Already in the library ({report.duplicates.length})</h3>
      <ul class="paths">
        {#each report.duplicates as duplicate (duplicate.path)}
          <li><span class="path">{duplicate.path}</span> <span class="muted">{REASONS[duplicate.reason]}</span></li>
        {/each}
      </ul>
    {/if}
    {#if report.failures.length > 0}
      <h3 class="error">Failed ({report.failures.length})</h3>
      <ul class="paths">
        {#each report.failures as failure (failure.path)}
          <li><span class="path">{failure.path}</span> <span class="error">{failure.error}</span></li>
        {/each}
      </ul>
    {/if}
  {:else if progress && busy}
    <p>
      {#if progress.stage === "scanning"}Looking for books…{:else if progress.stage === "reading"}Reading{:else}Saving{/if}
      {#if progress.total > 0}{progress.done} / {progress.total}{/if}
    </p>
    <progress max={progress.total || undefined} value={progress.total ? progress.done : undefined}></progress>
  {:else}
    <p class="muted">Choose files or folders, or drop them on the window.</p>
    <div class="pickers">
      <button type="button" onclick={() => pick("files")}>Add files…</button>
      <button type="button" onclick={() => pick("folders")}>Add folders…</button>
    </div>
    {#if paths.length > 0}
      <ul class="paths">
        {#each paths as path (path)}
          <li>
            <span class="path">{path}</span>
            <button type="button" class="remove" aria-label="Remove {path}" onclick={() => (paths = paths.filter((other) => other !== path))}
              >×</button
            >
          </li>
        {/each}
      </ul>
    {/if}
    {#if mode === "managed"}
      <label class="option">
        <input type="checkbox" bind:checked={inPlace} />
        Leave the files where they are (do not copy them into the library)
      </label>
    {/if}
  {/if}
  {#if error}
    <p class="error">{error}</p>
  {/if}

  {#snippet actions()}
    {#if report || error}
      <button type="button" class="primary" onclick={close}>Close</button>
    {:else}
      <button type="button" disabled={busy} onclick={close}>Cancel</button>
      <button type="button" class="primary" disabled={busy || paths.length === 0} onclick={start}>Import</button>
    {/if}
  {/snippet}
</Modal>

<style>
  .pickers {
    display: flex;
    gap: 0.5rem;
    margin-bottom: 0.8rem;
  }

  .paths {
    list-style: none;
    padding: 0;
    margin: 0 0 0.8rem;
    max-height: 16rem;
    overflow-y: auto;
  }

  .paths li {
    display: flex;
    gap: 0.5rem;
    align-items: baseline;
    justify-content: space-between;
    padding: 0.15rem 0;
    border-bottom: 1px solid var(--border);
  }

  .path {
    overflow-wrap: anywhere;
  }

  .remove {
    border: none;
    background: none;
  }

  .option {
    display: flex;
    gap: 0.4rem;
    align-items: center;
  }

  progress {
    width: 100%;
  }

  h3 {
    font-size: 0.95rem;
  }
</style>
