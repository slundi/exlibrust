<!-- Application shell: loads the library settings, applies the `[colours]`
     theme to :root (again after a settings reload) and shows the library
     screen, or a reader over it (EPUB or comic, by the book's format; the
     library stays mounted, so its search, selection and scroll are kept).
     Book files given to the application open in the reader when they are in
     the library (the open book is closed first, its place saved), else in
     the import dialog. -->
<script lang="ts">
  import { onMount } from "svelte";

  import Library from "./library/Library.svelte";
  import { type LibraryInfo, fileBook, libraryInfo, watchOpenFiles } from "./lib/api";
  import { errorMessage } from "./lib/format";
  import { type Reading, planOpening } from "./lib/opening";
  import { applyProperties } from "./lib/style";
  import { themeProperties } from "./lib/theme";
  import ComicReader from "./reader/ComicReader.svelte";
  import Reader from "./reader/Reader.svelte";

  let info = $state.raw<LibraryInfo | null>(null);
  let failure: string | null = $state(null);
  let reading = $state.raw<Reading | null>(null);
  let reader: { close: () => Promise<void> } | undefined = $state();
  let library: { importFiles: (paths: string[]) => void } | undefined = $state();

  function apply(loaded: LibraryInfo) {
    applyProperties(document.documentElement, themeProperties(loaded.colours));
    info = loaded;
  }

  async function openFiles(paths: string[]) {
    const found = await Promise.all(
      paths.map(async (path) => ({ path, book: await fileBook(path).catch(() => undefined) })),
    );
    const plan = planOpening(found);
    if (reading && plan.read) {
      await reader?.close();
    }
    if (plan.read) {
      reading = plan.read;
    }
    if (plan.imports.length > 0) {
      library?.importFiles(plan.imports);
    }
  }

  onMount(() => {
    libraryInfo()
      .then((loaded) => {
        apply(loaded);
        return watchOpenFiles((paths) => {
          openFiles(paths).catch((error: unknown) => console.error(error));
        });
      })
      .catch((error: unknown) => (failure = errorMessage(error)));
  });
</script>

{#if failure}
  <p class="error message">Cannot reach the application: {failure}</p>
{:else if !info}
  <p class="muted message">Opening the library…</p>
{:else}
  <Library bind:this={library} {info} active={reading === null} onopen={(book) => (reading = book)} onreload={apply} />
  {#if reading}
    {#key reading.id}
      {#if reading.format === "epub"}
        <Reader bind:this={reader} id={reading.id} config={info.reader} onclose={() => (reading = null)} />
      {:else}
        <ComicReader bind:this={reader} id={reading.id} onclose={() => (reading = null)} />
      {/if}
    {/key}
  {/if}
{/if}

<style>
  .message {
    padding: 2rem;
  }
</style>
