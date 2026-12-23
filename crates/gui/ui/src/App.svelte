<!-- First screen until the library screen (9.4): proves the IPC round trip,
     and runs the start-up folder sync with its progress over a Channel. -->
<script lang="ts">
  import {
    type About,
    type ImportProgress,
    type LibraryInfo,
    type Synced,
    about,
    libraryInfo,
    syncFolder,
  } from "./lib/api";

  const info: Promise<[About, LibraryInfo]> = Promise.all([about(), libraryInfo()]);
  let progress: ImportProgress | null = $state(null);
  let synced: Synced | null = $state(null);
  let syncError: string | null = $state(null);

  info
    .then(([, library]) => {
      if (library.sync_on_start) {
        return syncFolder((update) => (progress = update)).then((result) => (synced = result));
      }
    })
    .catch((error: { message?: string }) => (syncError = error.message ?? String(error)));
</script>

<main>
  {#await info}
    <p class="muted">Loading…</p>
  {:then [build, library]}
    <h1>{build.name} <span class="muted">{build.version}</span></h1>
    <p>Library: {library.root} ({library.mode})</p>
    {#if synced}
      <p>
        Folder synced: {synced.import.added.length} added, {synced.missing.length} missing.
      </p>
    {:else if progress}
      <p class="muted">Syncing the folder: {progress.stage} {progress.done} / {progress.total}</p>
    {/if}
    {#if syncError}
      <p class="error">{syncError}</p>
    {/if}
    <p>Opens {build.formats.join(", ")} files. The library screen comes next.</p>
  {:catch error}
    <p class="error">Cannot reach the application: {error.message ?? String(error)}</p>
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
