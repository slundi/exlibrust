<!-- First screen: proves the IPC round trip until the library screen (9.4). -->
<script lang="ts">
  import { type About, about } from "./lib/api";

  const info: Promise<About> = about();
</script>

<main>
  {#await info}
    <p class="muted">Loading…</p>
  {:then build}
    <h1>{build.name} <span class="muted">{build.version}</span></h1>
    <p>Opens {build.formats.join(", ")} files. The library screen comes next.</p>
  {:catch error}
    <p class="error">Cannot reach the application: {String(error)}</p>
  {/await}
</main>

<style>
  main {
    padding: 2rem;
  }

  h1 {
    color: var(--accent);
  }

  .muted {
    color: var(--muted);
  }

  .error {
    color: #c0392b;
  }
</style>
