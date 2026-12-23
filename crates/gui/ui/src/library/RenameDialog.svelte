<!-- Rename preview: old → new paths after the library's pattern; files
     outside the library move only under a chosen folder. -->
<script lang="ts">
  import Modal from "../common/Modal.svelte";
  import { type BookId, type RenamePlan, pickFolder, renameFiles, renamePreview } from "../lib/api";
  import { errorMessage, plural } from "../lib/format";

  let {
    ids,
    onclose,
  }: {
    ids: BookId[];
    /** `renamed`: files moved (0 when cancelled). */
    onclose: (renamed: number) => void;
  } = $props();

  let folder: string | null = $state(null);
  let plan: RenamePlan | null = $state(null);
  let busy = $state(false);
  let error: string | null = $state(null);

  async function preview() {
    error = null;
    try {
      plan = await renamePreview(ids, folder);
    } catch (failure) {
      error = errorMessage(failure);
    }
  }

  async function chooseFolder() {
    const chosen = await pickFolder("Folder for the files outside the library").catch((failure: unknown) => {
      error = errorMessage(failure);
      return null;
    });
    if (chosen) {
      folder = chosen;
      await preview();
    }
  }

  async function rename() {
    busy = true;
    error = null;
    try {
      onclose((await renameFiles(ids, folder)).length);
    } catch (failure) {
      error = errorMessage(failure);
      busy = false;
    }
  }

  preview();
</script>

<Modal title="Rename files" {busy} wide onclose={() => onclose(0)}>
  {#if plan}
    <p class="muted">Pattern: <code>{plan.pattern}</code></p>
    {#if plan.referenced > 0}
      <p>
        {plural(plan.referenced, "file")} outside the library
        {#if folder}
          will move under <code>{folder}</code>.
        {:else}
          {plan.referenced === 1 ? "stays" : "stay"} in place unless you choose a folder for {plan.referenced === 1 ? "it" : "them"}.
        {/if}
        <button type="button" disabled={busy} onclick={chooseFolder}>Choose a folder…</button>
      </p>
    {/if}
    {#if plan.renames.length === 0}
      <p>Every file already follows the pattern.</p>
    {:else}
      <ul class="moves">
        {#each plan.renames as move (move.from)}
          <li><span class="from">{move.from}</span><span class="to">→ {move.to}</span></li>
        {/each}
      </ul>
    {/if}
  {:else if !error}
    <p class="muted">Planning…</p>
  {/if}
  {#if error}
    <p class="error">{error}</p>
  {/if}

  {#snippet actions()}
    <button type="button" disabled={busy} onclick={() => onclose(0)}>Cancel</button>
    <button type="button" class="primary" disabled={busy || !plan || plan.renames.length === 0} onclick={rename}>
      Rename {plan ? plural(plan.renames.length, "file") : ""}
    </button>
  {/snippet}
</Modal>

<style>
  .moves {
    list-style: none;
    padding: 0;
    margin: 0;
    font-size: 0.85rem;
  }

  .moves li {
    display: flex;
    flex-direction: column;
    padding: 0.25rem 0;
    border-bottom: 1px solid var(--border);
    overflow-wrap: anywhere;
  }

  .from {
    color: var(--muted);
  }
</style>
