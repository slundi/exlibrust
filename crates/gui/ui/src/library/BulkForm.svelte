<!-- Bulk edit of the selected books: shared values pre-filled, each field
     kept (untouched), set (edited) or cleared; tags added / removed; series
     renumbered in the order shown. -->
<script lang="ts">
  import Modal from "../common/Modal.svelte";
  import { type BookId, type BulkEdited, type BulkText, type FormField, bulkShared, checkBulk, saveBulk } from "../lib/api";
  import { errorMessage, plural } from "../lib/format";
  import { BULK_FIELDS, type BulkField, type BulkValues, bulkInitial, bulkIsEmpty, bulkText, errorsByField } from "../lib/forms";
  import { Latest, debounce } from "../lib/latest";

  let { ids, onclose }: { ids: BookId[]; onclose: (edited: BulkEdited | null) => void } = $props();

  const LABELS: Record<BulkField, string> = {
    authors: "Authors",
    series: "Series",
    language: "Language",
    publisher: "Publisher",
    year: "Year",
    tags: "Tags",
  };

  let initial: BulkValues | null = $state(null);
  let values: BulkValues | null = $state(null);
  let differ: BulkField[] = $state([]);
  let cleared: BulkField[] = $state([]);
  let errors: Partial<Record<FormField, string>> = $state({});
  let busy = $state(false);
  let error: string | null = $state(null);

  const text = $derived(values && initial ? bulkText(values, initial, new Set(cleared)) : null);
  const latest = new Latest();
  const check = debounce(async (snapshot: BulkText) => {
    const generation = latest.next();
    try {
      const found = await checkBulk(snapshot);
      if (latest.isCurrent(generation)) {
        errors = errorsByField(found);
      }
    } catch (failure) {
      error = errorMessage(failure);
    }
  }, 200);

  async function load(books: BookId[]) {
    try {
      const shared = await bulkShared(books);
      initial = bulkInitial(shared);
      values = { ...initial };
      differ = BULK_FIELDS.filter((field) => shared[field] === null);
    } catch (failure) {
      error = errorMessage(failure);
    }
  }

  $effect(() => {
    load(ids);
  });

  $effect(() => {
    if (text) {
      check($state.snapshot(text));
    }
    return () => check.cancel();
  });

  function setCleared(field: BulkField, on: boolean) {
    cleared = on ? [...cleared, field] : cleared.filter((other) => other !== field);
  }

  async function save(event?: SubmitEvent) {
    event?.preventDefault();
    if (!text) {
      return;
    }
    busy = true;
    error = null;
    try {
      onclose(await saveBulk(ids, $state.snapshot(text)));
    } catch (failure) {
      error = errorMessage(failure);
      busy = false;
    }
  }
</script>

<Modal title="Edit {plural(ids.length, 'book')}" {busy} wide onclose={() => onclose(null)}>
  {#if values}
    <form id="bulk-form" class="form" onsubmit={save}>
      {#each BULK_FIELDS as field (field)}
        <label for="bulk-{field}">{LABELS[field]}</label>
        <div class="field">
          <input
            id="bulk-{field}"
            type="text"
            bind:value={values[field]}
            disabled={busy || cleared.includes(field)}
            placeholder={differ.includes(field) ? "different values: kept unless you type one" : ""}
            aria-invalid={field in errors}
          />
          {#if errors[field]}<span class="error">{errors[field]}</span>{/if}
        </div>
        <label class="clear">
          <input
            type="checkbox"
            checked={cleared.includes(field)}
            disabled={busy}
            onchange={(event) => setCleared(field, event.currentTarget.checked)}
          />
          clear
        </label>
      {/each}
      <label for="bulk-renumber">Number from</label>
      <div class="field">
        <input id="bulk-renumber" type="text" bind:value={values.renumber_from} disabled={busy} aria-invalid={"number" in errors} />
        <span class="muted hint">series numbers given in the order shown, from this one</span>
        {#if errors.number}<span class="error">{errors.number}</span>{/if}
      </div>
      <div></div>
      <label for="bulk-add">Add tags</label>
      <div class="field">
        <input id="bulk-add" type="text" bind:value={values.add_tags} disabled={busy} />
        <span class="muted hint">separated by ;</span>
      </div>
      <div></div>
      <label for="bulk-remove">Remove tags</label>
      <div class="field">
        <input id="bulk-remove" type="text" bind:value={values.remove_tags} disabled={busy} />
      </div>
      <div></div>
    </form>
  {:else if !error}
    <p class="muted">Loading…</p>
  {/if}
  {#if error}
    <p class="error">{error}</p>
  {/if}

  {#snippet actions()}
    <button type="button" disabled={busy} onclick={() => onclose(null)}>Cancel</button>
    <button
      type="submit"
      form="bulk-form"
      class="primary"
      disabled={busy || !text || bulkIsEmpty(text) || Object.keys(errors).length > 0}>Save</button
    >
  {/snippet}
</Modal>

<style>
  .form {
    display: grid;
    grid-template-columns: max-content 1fr max-content;
    gap: 0.5rem 0.8rem;
    align-items: start;
  }

  .form > label {
    padding-top: 0.3rem;
  }

  .field {
    display: flex;
    flex-direction: column;
  }

  .hint {
    font-size: 0.8rem;
  }

  .clear {
    display: flex;
    gap: 0.3rem;
    align-items: center;
    padding-top: 0.3rem;
    color: var(--muted);
    font-size: 0.85rem;
  }

  input[aria-invalid="true"] {
    border-color: var(--error);
  }
</style>
