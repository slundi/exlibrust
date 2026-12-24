<!-- Application shell: loads the library settings, applies the `[colours]`
     theme to :root and shows the library screen, or the reader over it (the
     library stays mounted, so its search, selection and scroll are kept). -->
<script lang="ts">
  import Library from "./library/Library.svelte";
  import { type BookSummary, type LibraryInfo, libraryInfo } from "./lib/api";
  import { errorMessage } from "./lib/format";
  import { applyProperties } from "./lib/style";
  import { themeProperties } from "./lib/theme";
  import Reader from "./reader/Reader.svelte";

  const info: Promise<LibraryInfo> = libraryInfo().then((loaded) => {
    applyProperties(document.documentElement, themeProperties(loaded.colours));
    return loaded;
  });

  let reading: BookSummary | null = $state(null);
</script>

{#await info}
  <p class="muted message">Opening the library…</p>
{:then library}
  <Library info={library} active={reading === null} onopen={(book) => (reading = book)} />
  {#if reading}
    {#key reading.id}
      <Reader id={reading.id} config={library.reader} onclose={() => (reading = null)} />
    {/key}
  {/if}
{:catch error}
  <p class="error message">Cannot reach the application: {errorMessage(error)}</p>
{/await}

<style>
  .message {
    padding: 2rem;
  }
</style>
