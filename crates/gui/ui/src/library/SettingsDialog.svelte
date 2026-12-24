<!-- Settings: the configuration file (a commented TOML template, edited in
     the user's editor, not here), opened in the default editor, then
     reloaded: [reader], [colours], [devices] and the rename pattern apply at
     once, the library folder, [import] and [online] at the next start. -->
<script lang="ts">
  import { onMount } from "svelte";

  import Modal from "../common/Modal.svelte";
  import { type LibraryInfo, type SettingsFile, openSettings, reloadSettings, settingsFile } from "../lib/api";
  import { errorMessage } from "../lib/format";
  import { reloadedText } from "../lib/opening";

  let {
    onreload,
    onclose,
  }: {
    /** The settings after a reload, to apply again. */
    onreload: (info: LibraryInfo) => void;
    onclose: () => void;
  } = $props();

  let file = $state.raw<SettingsFile | null>(null);
  let busy = $state(false);
  let notice: { text: string; error: boolean } | null = $state(null);

  async function run(job: () => Promise<string>) {
    if (busy) {
      return;
    }
    busy = true;
    notice = null;
    try {
      notice = { text: await job(), error: false };
    } catch (failure) {
      notice = { text: errorMessage(failure), error: true };
    } finally {
      busy = false;
    }
  }

  function open() {
    run(async () => {
      await openSettings();
      file = await settingsFile();
      return "Opened in the editor: save it, then reload.";
    });
  }

  function reload() {
    run(async () => {
      const reloaded = await reloadSettings();
      onreload(reloaded.info);
      return reloadedText(reloaded);
    });
  }

  onMount(() => {
    settingsFile()
      .then((found) => (file = found))
      .catch((failure: unknown) => (notice = { text: errorMessage(failure), error: true }));
  });
</script>

<Modal title="Settings" {busy} {onclose}>
  <p>The settings live in a configuration file, a commented template to edit in your text editor.</p>
  {#if file}
    <p class="path"><code>{file.path}</code>{#if !file.exists}<span class="muted"> (missing: opening it writes the template again)</span>{/if}</p>
  {/if}
  <p class="muted small">
    Reloading applies <code>[reader]</code>, <code>[colours]</code>, <code>[devices]</code> and the rename pattern at once; the library
    folder, <code>[import]</code> and <code>[online]</code> at the next start. Keys (<code>[keys.*]</code>) are the terminal UI's.
  </p>
  {#if notice}
    <p class={notice.error ? "error" : "success"}>{notice.text}</p>
  {/if}

  {#snippet actions()}
    <button type="button" disabled={busy} onclick={open}>Open in the editor</button>
    <button type="button" disabled={busy} onclick={reload}>Reload</button>
    <span class="spacer"></span>
    <button type="button" class="primary" disabled={busy} onclick={onclose}>Close</button>
  {/snippet}
</Modal>

<style>
  .path {
    overflow-wrap: anywhere;
  }

  .small {
    font-size: 0.85rem;
  }

  .spacer {
    flex: 1;
  }
</style>
