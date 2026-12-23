<!-- Remove confirmation: the books leave the catalogue, their files kept or
     deleted. -->
<script lang="ts">
  import Modal from "../common/Modal.svelte";
  import { type BookId, type LibraryMode, removeBooks } from "../lib/api";
  import { errorMessage, plural } from "../lib/format";

  let {
    ids,
    titles,
    mode,
    onclose,
  }: {
    ids: BookId[];
    titles: string[];
    mode: LibraryMode;
    /** `removed`: books removed (0 when cancelled). */
    onclose: (removed: number) => void;
  } = $props();

  let files: "keep" | "delete" = $state("keep");
  let busy = $state(false);
  let error: string | null = $state(null);

  async function remove() {
    busy = true;
    error = null;
    try {
      onclose(await removeBooks(ids, files));
    } catch (failure) {
      error = errorMessage(failure);
      busy = false;
    }
  }
</script>

<Modal title="Remove {plural(ids.length, 'book')}" {busy} onclose={() => onclose(0)}>
  <ul class="titles">
    {#each titles.slice(0, 8) as title, index (index)}
      <li>{title}</li>
    {/each}
    {#if titles.length > 8}
      <li class="muted">and {titles.length - 8} more</li>
    {/if}
  </ul>
  <fieldset>
    <label><input type="radio" bind:group={files} value="keep" /> Keep the files on disk</label>
    <label><input type="radio" bind:group={files} value="delete" /> Delete the files</label>
  </fieldset>
  {#if files === "delete"}
    <p class="warning">
      {#if mode === "referenced"}
        The files are deleted where they are, outside any library folder.
      {:else}
        The files are deleted from the library folder.
      {/if}
      This cannot be undone.
    </p>
  {/if}
  {#if error}
    <p class="error">{error}</p>
  {/if}

  {#snippet actions()}
    <button type="button" disabled={busy} onclick={() => onclose(0)}>Cancel</button>
    <button type="button" class="primary" disabled={busy} onclick={remove}>Remove</button>
  {/snippet}
</Modal>

<style>
  .titles {
    margin: 0 0 0.8rem;
    padding-left: 1.2rem;
  }

  fieldset {
    border: none;
    padding: 0;
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
  }

  .warning {
    color: var(--warning);
  }
</style>
