<!-- Online metadata for many books: confirmation, progress, then the summary
     (updated, up to date, unsure, failed) with the offer to write the
     updated books into their EPUB files. Only certain matches are applied. -->
<script lang="ts">
  import Modal from "../common/Modal.svelte";
  import { type BookId, type Count, type FetchCounts, fetchMetadataMany } from "../lib/api";
  import { fetchSummary } from "../lib/fetch";
  import { errorMessage, plural } from "../lib/format";

  let {
    ids,
    offline,
    onclose,
  }: {
    ids: BookId[];
    /** `[online] offline`: answers come from the cache only. */
    offline: boolean;
    /** The counts once the fetch ran, and whether to write the updated books
     * into their files. */
    onclose: (done: { counts: FetchCounts; write: boolean } | null) => void;
  } = $props();

  let progress: Count | null = $state(null);
  let counts = $state.raw<FetchCounts | null>(null);
  let error: string | null = $state(null);
  const busy = $derived(progress !== null && counts === null && error === null);

  async function fetch() {
    progress = { done: 0, total: ids.length };
    try {
      counts = await fetchMetadataMany(ids, (update) => (progress = update));
    } catch (failure) {
      error = errorMessage(failure);
    }
  }

  function close(write = false) {
    onclose(counts ? { counts, write } : null);
  }
</script>

<Modal title="Fetch metadata" {busy} onclose={() => close()}>
  {#if counts}
    <ul class="summary">
      {#each fetchSummary(counts) as part, index (index)}
        <li>{part}</li>
      {/each}
    </ul>
    {#if counts.updated.length > 0}
      <p>Write the new metadata of the {plural(counts.updated.length, "updated book")} into their EPUB files too?</p>
    {/if}
  {:else if progress}
    <p>Fetching {progress.done} / {progress.total}</p>
    <progress max={progress.total} value={progress.done}></progress>
  {:else}
    <p>Fetch metadata online for {plural(ids.length, "book")}?</p>
    <p class="muted">Only certain matches are applied: the same ISBN, or the title and the authors.</p>
    <p class="muted">Locked fields are kept; the others may be replaced. Missing covers are added.</p>
  {/if}
  {#if offline}
    <p class="muted">Offline mode: only answers already in the cache are used.</p>
  {/if}
  {#if error}
    <p class="error">{error}</p>
  {/if}

  {#snippet actions()}
    {#if counts && counts.updated.length > 0}
      <button type="button" onclick={() => close()}>Not now</button>
      <button type="button" class="primary" onclick={() => close(true)}>Write into the files…</button>
    {:else if counts || error}
      <button type="button" class="primary" onclick={() => close()}>Close</button>
    {:else}
      <button type="button" disabled={busy} onclick={() => close()}>Cancel</button>
      <button type="button" class="primary" disabled={busy} onclick={fetch}>Fetch</button>
    {/if}
  {/snippet}
</Modal>

<style>
  .summary {
    margin: 0 0 0.8rem;
    padding-left: 1.2rem;
  }

  progress {
    width: 100%;
  }
</style>
