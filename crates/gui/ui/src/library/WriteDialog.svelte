<!-- Writes the library metadata into the EPUB files of the selected books
     (other formats are skipped), with progress and counts. -->
<script lang="ts">
  import Modal from "../common/Modal.svelte";
  import { type BookId, type Count, type WriteCounts, writeMetadataMany } from "../lib/api";
  import { errorMessage, plural } from "../lib/format";

  let { ids, onclose }: { ids: BookId[]; onclose: () => void } = $props();

  let progress: Count | null = $state(null);
  let counts: WriteCounts | null = $state(null);
  let error: string | null = $state(null);
  const busy = $derived(progress !== null && counts === null && error === null);

  async function write() {
    progress = { done: 0, total: ids.length };
    try {
      counts = await writeMetadataMany(ids, (update) => (progress = update));
    } catch (failure) {
      error = errorMessage(failure);
    }
  }
</script>

<Modal title="Write metadata into files" {busy} {onclose}>
  {#if counts}
    <p class="success">{plural(counts.written, "file")} written.</p>
    {#if counts.skipped > 0}<p class="muted">{plural(counts.skipped, "book")} without an EPUB file skipped.</p>{/if}
    {#if counts.failed > 0}<p class="error">{plural(counts.failed, "file")} could not be written (see the log).</p>{/if}
  {:else if progress}
    <p>Writing {progress.done} / {progress.total}</p>
    <progress max={progress.total} value={progress.done}></progress>
  {:else}
    <p>
      The catalogue metadata of {plural(ids.length, "book")} is written into their EPUB files. Comics
      are skipped.
    </p>
  {/if}
  {#if error}
    <p class="error">{error}</p>
  {/if}

  {#snippet actions()}
    {#if counts || error}
      <button type="button" class="primary" onclick={onclose}>Close</button>
    {:else}
      <button type="button" disabled={busy} onclick={onclose}>Cancel</button>
      <button type="button" class="primary" disabled={busy} onclick={write}>Write</button>
    {/if}
  {/snippet}
</Modal>

<style>
  progress {
    width: 100%;
  }
</style>
