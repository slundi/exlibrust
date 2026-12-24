<!-- The e-readers: detected readers and profiles with a fixed path
     (refreshed on demand), the free space and the books sent from this
     library to the chosen one, which can be deleted from it. -->
<script lang="ts">
  import { onMount } from "svelte";

  import Modal from "../common/Modal.svelte";
  import { type BookId, type Device, type DeviceBooks, deviceBooks, devices, removeFromDevice } from "../lib/api";
  import { deviceFacts } from "../lib/devices";
  import { errorMessage, formatDate, formatSize, plural } from "../lib/format";
  import { Latest } from "../lib/latest";

  let { onclose }: { onclose: () => void } = $props();

  let list = $state.raw<Device[] | null>(null);
  let chosen = $state(0);
  let books = $state.raw<DeviceBooks | null>(null);
  /** Copy waiting for the confirmation of its deletion. */
  let confirming: BookId | null = $state(null);
  let busy = $state(false);
  let notice: { text: string; error: boolean } | null = $state(null);
  const loads = new Latest();

  const device = $derived(list?.[chosen] ?? null);

  async function refresh() {
    list = null;
    books = null;
    notice = null;
    try {
      list = await devices();
      chosen = Math.min(chosen, Math.max(list.length - 1, 0));
      await load();
    } catch (error) {
      list = [];
      notice = { text: errorMessage(error), error: true };
    }
  }

  async function load() {
    const generation = loads.next();
    books = null;
    confirming = null;
    if (!device) {
      return;
    }
    try {
      const answer = await deviceBooks(device);
      if (loads.isCurrent(generation)) {
        books = answer;
      }
    } catch (error) {
      notice = { text: errorMessage(error), error: true };
    }
  }

  function choose(index: number) {
    chosen = index;
    notice = null;
    load();
  }

  async function remove(id: BookId, title: string) {
    if (!device || busy) {
      return;
    }
    busy = true;
    try {
      books = await removeFromDevice(id, device);
      notice = { text: `Deleted “${title}” from ${device.label}.`, error: false };
    } catch (error) {
      notice = { text: errorMessage(error), error: true };
    } finally {
      busy = false;
      confirming = null;
    }
  }

  onMount(refresh);
</script>

<Modal title="E-readers" wide {busy} {onclose}>
  {#if list === null}
    <p class="muted">Looking for e-readers…</p>
  {:else if list.length === 0}
    <p>No e-reader found. Connect one (USB mass storage) or add a profile with a <code>path</code> in <code>[devices]</code>, then refresh.</p>
  {:else}
    <div class="tabs" role="tablist" aria-label="E-readers">
      {#each list as each, index (each.key)}
        <button type="button" role="tab" aria-selected={index === chosen} onclick={() => choose(index)}>{each.label}</button>
      {/each}
    </div>
    {#if device}
      <p class="muted small">
        {deviceFacts(device).join(" · ")} · {device.root}
        {#if books?.free != null}· {formatSize(books.free)} free{/if}
      </p>
      {#if books === null}
        <p class="muted">Reading the books on {device.label}…</p>
      {:else if books.copies.length === 0}
        <p>No book was sent to {device.label} from this library.</p>
      {:else}
        <p>{plural(books.copies.length, "book")} sent from this library:</p>
        <table>
          <thead>
            <tr><th>Title</th><th>File</th><th>Size</th><th>Sent</th><th></th></tr>
          </thead>
          <tbody>
            {#each books.copies as copy (copy.book_id)}
              {const title = $derived(copy.title?.trim() || "Untitled")}
              <tr>
                <td>{title}</td>
                <td class="muted path">{copy.path}</td>
                <td class="number">{formatSize(copy.size)}</td>
                <td>{formatDate(copy.sent_at)}</td>
                <td class="actions">
                  {#if confirming === copy.book_id}
                    <button type="button" class="danger" disabled={busy} onclick={() => remove(copy.book_id, title)}>Delete it</button>
                    <button type="button" disabled={busy} onclick={() => (confirming = null)}>Keep</button>
                  {:else}
                    <button type="button" disabled={busy} title="Delete the file from the e-reader" onclick={() => (confirming = copy.book_id)}
                      >Delete…</button
                    >
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
    {/if}
  {/if}
  {#if notice}
    <p class={notice.error ? "error" : "success"}>{notice.text}</p>
  {/if}

  {#snippet actions()}
    <button type="button" disabled={busy} onclick={refresh}>Refresh</button>
    <span class="spacer"></span>
    <button type="button" class="primary" disabled={busy} onclick={onclose}>Close</button>
  {/snippet}
</Modal>

<style>
  .tabs {
    display: flex;
    flex-wrap: wrap;
    gap: 0.3rem;
    margin-bottom: 0.5rem;
  }

  .tabs button[aria-selected="true"] {
    border-color: var(--accent);
    color: var(--accent);
  }

  .small {
    font-size: 0.8rem;
  }

  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.9rem;
  }

  th {
    text-align: left;
    color: var(--muted);
    font-weight: normal;
  }

  th,
  td {
    padding: 0.25rem 0.4rem;
    border-bottom: 1px solid var(--border);
  }

  .path {
    overflow-wrap: anywhere;
  }

  .number {
    white-space: nowrap;
    text-align: right;
  }

  .actions {
    white-space: nowrap;
    text-align: right;
  }

  .danger {
    border-color: var(--error);
    color: var(--error);
  }

  .spacer {
    flex: 1;
  }
</style>
