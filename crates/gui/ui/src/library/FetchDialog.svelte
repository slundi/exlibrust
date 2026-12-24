<!-- Online metadata for one book: what was searched, providers that failed or
     need a key, the ranked candidates (the certain one marked), and for the
     highlighted one its cover, score reasons and the resulting fields
     (changed and locked ones marked). Apply (Enter, double click), use its
     cover, search again. -->
<script lang="ts">
  import { onMount } from "svelte";

  import Modal from "../common/Modal.svelte";
  import {
    type BookId,
    type Candidates,
    type MatchPreview,
    applyCandidateCover,
    applyMatch,
    candidateCoverUrl,
    fetchCandidates,
    previewMatch,
  } from "../lib/api";
  import {
    appliedText,
    candidateTitle,
    changesAnything,
    missingKeyNotes,
    percent,
    pickKey,
    providerName,
    queryText,
    resultRows,
    scoreReasons,
  } from "../lib/fetch";
  import { errorMessage } from "../lib/format";
  import { Latest } from "../lib/latest";

  type Notice = { text: string; error: boolean };

  let {
    id,
    title,
    offline,
    onclose,
  }: {
    id: BookId;
    title: string;
    /** `[online] offline`: answers come from the cache only. */
    offline: boolean;
    /** What happened (for the status line), and whether the book changed. */
    onclose: (notice: Notice | null, changed: boolean) => void;
  } = $props();

  let found = $state.raw<Candidates | null>(null);
  let failed: string | null = $state(null);
  let selected = $state(0);
  let preview = $state.raw<MatchPreview | null>(null);
  let busy: string | null = $state(null);
  let notice: Notice | null = $state(null);
  let searches = $state(0);
  let coverMissing: string | null = $state(null);
  let coverChanged = false;
  let list: HTMLElement | undefined = $state();
  const previews = new Latest();

  const current = $derived(found?.ranked[selected] ?? null);
  const coverSrc = $derived(current?.candidate.cover_url ? candidateCoverUrl(selected, searches) : null);
  const rows = $derived(preview && found ? resultRows(preview.metadata, preview.changed, found.locked) : []);
  const coverFrom = $derived(preview?.cover != null ? found?.ranked[preview.cover]?.candidate.provider : undefined);
  const notes = $derived(found ? [...missingKeyNotes(found.missing_key), ...found.failures] : []);

  async function search() {
    searches += 1;
    const generation = searches;
    found = null;
    failed = null;
    preview = null;
    notice = null;
    selected = 0;
    try {
      const answer = await fetchCandidates(id);
      if (generation === searches) {
        found = answer;
        await select(answer.certain ?? 0);
      }
    } catch (failure) {
      if (generation === searches) {
        failed = errorMessage(failure);
      }
    }
  }

  async function select(index: number, focus = false) {
    if (!found || index >= found.ranked.length) {
      return;
    }
    selected = index;
    if (focus) {
      list?.querySelector<HTMLElement>(`[data-index="${index}"]`)?.focus();
    }
    const generation = previews.next();
    try {
      const answer = await previewMatch(id, index);
      if (previews.isCurrent(generation)) {
        preview = answer;
      }
    } catch (failure) {
      notice = { text: errorMessage(failure), error: true };
    }
  }

  async function apply() {
    if (!preview || busy) {
      return;
    }
    if (!changesAnything(preview.changed, preview.cover)) {
      notice = { text: "Nothing to change: the book already has these values.", error: false };
      return;
    }
    busy = "Applying the match…";
    try {
      const applied = await applyMatch(id, selected);
      onclose(appliedText(applied), true);
    } catch (failure) {
      notice = { text: errorMessage(failure), error: true };
      busy = null;
    }
  }

  async function useCover() {
    if (busy || !found) {
      return;
    }
    busy = "Downloading the cover…";
    try {
      await applyCandidateCover(id, selected);
      coverChanged = true;
      found = { ...found, has_cover: true };
      notice = { text: "Cover updated.", error: false };
      await select(selected);
    } catch (failure) {
      notice = { text: errorMessage(failure), error: true };
    } finally {
      busy = null;
    }
  }

  function close() {
    onclose(coverChanged ? { text: "Cover updated.", error: false } : null, coverChanged);
  }

  function onkeydown(event: KeyboardEvent) {
    const action = pickKey(event.key, selected, found?.ranked.length ?? 0);
    if (!action) {
      return;
    }
    event.preventDefault();
    if (action.kind === "apply") {
      apply();
    } else {
      select(action.index, true);
    }
  }

  onMount(search);
</script>

<Modal title="Metadata for “{title}”" wide busy={busy !== null} onclose={close}>
  {#if offline}
    <p class="muted">Offline mode: only answers already in the cache are used.</p>
  {/if}
  {#if failed}
    <p class="error">The search failed: {failed}</p>
  {:else if !found}
    <p class="muted">Asking the online databases…</p>
  {:else}
    <p class="muted">{queryText(found.query)}</p>
    {#each notes as note, index (index)}
      <p class="warning note">{note}</p>
    {/each}
    {#if found.ranked.length === 0}
      {#if found.query}<p><strong>No candidates found.</strong></p>{/if}
    {:else}
      <div class="picker">
        <ol class="candidates" aria-label="Candidates" bind:this={list}>
          {#each found.ranked as scored, index (index)}
            <li>
              <button
                type="button"
                data-index={index}
                class={{ current: index === selected }}
                aria-current={index === selected}
                tabindex={index === selected ? 0 : -1}
                onclick={() => select(index)}
                ondblclick={apply}
                {onkeydown}
              >
                <span class="percent">{percent(scored.score.total)}</span>
                <span class="name">
                  {candidateTitle(scored.candidate)}
                  {#if scored.candidate.metadata.year !== null}<span class="muted">({scored.candidate.metadata.year})</span>{/if}
                </span>
                {#if index === found.certain}<span class="badge certain" title="Certain enough to apply without asking">certain</span>{/if}
                <span class="muted provider">{providerName(scored.candidate.provider)}</span>
              </button>
            </li>
          {/each}
        </ol>
        {#if current}
          <section class="detail" aria-label="Highlighted candidate">
            <div class="cover">
              {#if coverSrc && coverMissing !== coverSrc}
                <img src={coverSrc} alt="Cover from {providerName(current.candidate.provider)}" onerror={() => (coverMissing = coverSrc)} />
              {:else}
                <p class="muted">No cover</p>
              {/if}
            </div>
            <div class="fields">
              <p>
                <strong>Score {percent(current.score.total)}</strong>
                <span class="muted">({scoreReasons(current.score).join(", ")})</span>
              </p>
              <dl>
                {#each rows as row (row.field)}
                  <dt class="muted">{row.label}</dt>
                  <dd class={{ changed: row.changed }}>
                    {row.value}{#if row.changed}<span aria-label="changes"> •</span>{/if}
                    {#if row.locked}<span class="badge locked">locked</span>{/if}
                  </dd>
                {/each}
                {#if coverFrom}
                  <dt class="muted">Cover</dt>
                  <dd class="changed">from {providerName(coverFrom)} •</dd>
                {/if}
              </dl>
              <p class="muted small">• changes on apply; locked fields are kept.</p>
            </div>
          </section>
        {/if}
      </div>
    {/if}
  {/if}
  {#if busy}
    <p class="muted">{busy}</p>
  {:else if notice}
    <p class={notice.error ? "error" : "success"}>{notice.text}</p>
  {/if}

  {#snippet actions()}
    <button type="button" disabled={busy !== null || (!found && !failed)} onclick={search}>Search again</button>
    <span class="spacer"></span>
    <button type="button" disabled={busy !== null} onclick={close}>Close</button>
    <button
      type="button"
      title={current?.candidate.cover_url ? "Make this cover the book's" : "This candidate has no cover"}
      disabled={busy !== null || !current?.candidate.cover_url}
      onclick={useCover}>Use cover</button
    >
    <button type="button" class="primary" title="Apply (Enter)" disabled={busy !== null || !preview} onclick={apply}>Apply</button>
  {/snippet}
</Modal>

<style>
  .note {
    margin: 0.2rem 0;
    font-size: 0.85rem;
    overflow-wrap: anywhere;
  }

  .picker {
    display: grid;
    grid-template-columns: minmax(14rem, 2fr) 3fr;
    gap: 1rem;
    min-height: 18rem;
  }

  .candidates {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: 55vh;
    overflow: auto;
    border: 1px solid var(--border);
    border-radius: 4px;
  }

  .candidates button {
    display: flex;
    gap: 0.5rem;
    align-items: baseline;
    width: 100%;
    border: none;
    border-radius: 0;
    background: none;
    padding: 0.3rem 0.5rem;
    text-align: left;
  }

  .candidates button.current {
    background: var(--selection);
  }

  .percent {
    min-width: 2.8rem;
    font-variant-numeric: tabular-nums;
  }

  .name {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .provider {
    font-size: 0.8rem;
    white-space: nowrap;
  }

  .badge.certain {
    color: var(--success);
  }

  .detail {
    display: grid;
    grid-template-columns: 8rem 1fr;
    gap: 0.8rem;
    align-content: start;
  }

  .cover img {
    display: block;
    width: 100%;
    max-height: 12rem;
    object-fit: contain;
  }

  .fields p {
    margin-top: 0;
  }

  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 0.2rem 0.8rem;
    margin: 0;
  }

  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }

  dd.changed {
    color: var(--accent);
  }

  .small {
    font-size: 0.8rem;
  }

  .spacer {
    flex: 1;
  }
</style>
