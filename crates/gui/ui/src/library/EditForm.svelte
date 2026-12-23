<!-- Metadata edit form of one book: checked by core as you type (number,
     year, ISBN), locks chosen per field; changed fields are locked on save. -->
<script lang="ts">
  import Modal from "../common/Modal.svelte";
  import {
    type Book,
    type BookId,
    type FieldName,
    type FieldSet,
    type FormField,
    type MetadataText,
    bookDetail,
    checkEdit,
    saveEdit,
  } from "../lib/api";
  import { errorMessage } from "../lib/format";
  import { FIELD_LOCK, changedFields, errorsByField, locksAfterSave } from "../lib/forms";
  import { Latest, debounce } from "../lib/latest";

  let { id, onclose }: { id: BookId; onclose: (saved: Book | null) => void } = $props();

  const FIELDS: { key: keyof MetadataText; label: string; hint?: string; lock: boolean }[] = [
    { key: "title", label: "Title", lock: true },
    { key: "authors", label: "Authors", hint: "separated by ;", lock: true },
    { key: "series", label: "Series", lock: true },
    { key: "number", label: "Number", hint: "in the series", lock: false },
    { key: "language", label: "Language", lock: true },
    { key: "publisher", label: "Publisher", lock: true },
    { key: "year", label: "Year", lock: true },
    { key: "isbn", label: "ISBN", lock: true },
    { key: "tags", label: "Tags", hint: "separated by ;", lock: true },
  ];

  let original: MetadataText | null = $state(null);
  let text: MetadataText | null = $state(null);
  let locked: FieldSet = $state([]);
  let errors: Partial<Record<FormField, string>> = $state({});
  let busy = $state(false);
  let error: string | null = $state(null);

  const changed = $derived(text && original ? changedFields(text, original) : []);
  const locks = $derived(locksAfterSave(locked, changed));
  const latest = new Latest();
  const check = debounce(async (snapshot: MetadataText) => {
    const generation = latest.next();
    try {
      const found = await checkEdit(id, snapshot);
      if (latest.isCurrent(generation)) {
        errors = errorsByField(found);
      }
    } catch (failure) {
      error = errorMessage(failure);
    }
  }, 200);

  async function load(book: BookId) {
    try {
      const detail = await bookDetail(book);
      original = detail.text;
      text = { ...detail.text };
      locked = [...detail.book.locked];
    } catch (failure) {
      error = errorMessage(failure);
    }
  }

  $effect(() => {
    load(id);
  });

  $effect(() => {
    if (text) {
      check($state.snapshot(text));
    }
    return () => check.cancel();
  });

  function setLock(field: FieldName, on: boolean) {
    locked = on ? [...locked, field] : locked.filter((other) => other !== field);
  }

  async function save(event?: SubmitEvent) {
    event?.preventDefault();
    if (!text) {
      return;
    }
    busy = true;
    error = null;
    try {
      onclose(await saveEdit(id, $state.snapshot(text), locked));
    } catch (failure) {
      error = errorMessage(failure);
      busy = false;
    }
  }
</script>

{#snippet lock(field: FieldName)}
  <label class="lock" title={changed.includes(field) ? "Changed fields are locked on save" : "Keep on metadata updates"}>
    <input
      type="checkbox"
      checked={locks.includes(field)}
      disabled={busy || changed.includes(field)}
      onchange={(event) => setLock(field, event.currentTarget.checked)}
    />
    locked
  </label>
{/snippet}

<Modal title="Edit metadata" {busy} wide onclose={() => onclose(null)}>
  {#if text}
    <form id="edit-form" class="form" onsubmit={save}>
      {#each FIELDS as field (field.key)}
        <label for="edit-{field.key}">{field.label}</label>
        <div class="field">
          <input id="edit-{field.key}" type="text" bind:value={text[field.key]} disabled={busy} aria-invalid={field.key in errors} />
          {#if field.hint}<span class="muted hint">{field.hint}</span>{/if}
          {#if errors[field.key]}<span class="error">{errors[field.key]}</span>{/if}
        </div>
        <div>{#if field.lock}{@render lock(FIELD_LOCK[field.key])}{/if}</div>
      {/each}
      <label for="edit-synopsis">Synopsis</label>
      <div class="field">
        <textarea id="edit-synopsis" rows="6" bind:value={text.synopsis} disabled={busy}></textarea>
      </div>
      <div>{@render lock("synopsis")}</div>
    </form>
  {:else if !error}
    <p class="muted">Loading…</p>
  {/if}
  {#if error}
    <p class="error">{error}</p>
  {/if}

  {#snippet actions()}
    <button type="button" disabled={busy} onclick={() => onclose(null)}>Cancel</button>
    <button type="submit" form="edit-form" class="primary" disabled={busy || !text || Object.keys(errors).length > 0}>Save</button>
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

  .lock {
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
