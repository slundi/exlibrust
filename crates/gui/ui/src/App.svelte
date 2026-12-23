<!-- Application shell: loads the library settings, applies the `[colours]`
     theme to :root and shows the library screen. -->
<script lang="ts">
  import Library from "./library/Library.svelte";
  import { type LibraryInfo, libraryInfo } from "./lib/api";
  import { errorMessage } from "./lib/format";
  import { applyProperties } from "./lib/style";
  import { themeProperties } from "./lib/theme";

  const info: Promise<LibraryInfo> = libraryInfo().then((loaded) => {
    applyProperties(document.documentElement, themeProperties(loaded.colours));
    return loaded;
  });
</script>

{#await info}
  <p class="muted message">Opening the library…</p>
{:then library}
  <Library info={library} />
{:catch error}
  <p class="error message">Cannot reach the application: {errorMessage(error)}</p>
{/await}

<style>
  .message {
    padding: 2rem;
  }
</style>
