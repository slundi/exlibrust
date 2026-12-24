<!-- Duplicates: a scan with progress (content signatures, then rating), the
     groups with their confidence and similarity, the copies of the chosen
     group with their quality reasons and points, the copy to keep (the
     recommended one first). Merge after its dry run (keep the others' files,
     delete them or attach them as formats), keep both (until the next
     scan), or mark them as not duplicates. The groups stay for the next
     opening. -->
<script lang="ts">
  import { onMount } from "svelte";

  import Modal from "../common/Modal.svelte";
  import {
    type DuplicateGroup,
    type MergePlan,
    type ScanProgress,
    dismissDuplicates,
    mergeBooks,
    planMerge,
    scanDuplicates,
  } from "../lib/api";
  import {
    MERGE_CHOICES,
    type MergeChoice,
    confidenceKind,
    confidenceName,
    copyFacts,
    forgetGroup,
    mergeFacts,
    mergeIds,
    pointsLabel,
    reasonText,
    relativePath,
    scanStage,
  } from "../lib/duplicates";
  import { errorMessage, plural, titleOf } from "../lib/format";

  let {
    groups = $bindable(),
    root,
    onclose,
  }: {
    /** Groups of the last scan (`null`: none yet), kept between openings. */
    groups: DuplicateGroup[] | null;
    /** Library folder, left out of the paths shown. */
    root: string;
    /** Whether books were merged (the list changed). */
    onclose: (changed: boolean) => void;
  } = $props();

  let progress = $state.raw<ScanProgress | null>(null);
  let selected = $state(0);
  let keep = $state(0);
  let choice: MergeChoice = $state(MERGE_CHOICES[0]!);
  let plan = $state.raw<MergePlan | null>(null);
  let busy: string | null = $state(null);
  let notice: { text: string; error: boolean } | null = $state(null);
  let changed = false;

  const group = $derived(groups?.[selected] ?? null);
  const scanning = $derived(progress !== null);

  async function scan() {
    progress = { stage: "signatures", done: 0, total: 0 };
    notice = null;
    plan = null;
    try {
      groups = await scanDuplicates((update) => (progress = update));
      pick(0);
    } catch (error) {
      notice = { text: `The scan failed: ${errorMessage(error)}`, error: true };
    } finally {
      progress = null;
    }
  }

  function pick(index: number) {
    selected = index;
    keep = 0;
    plan = null;
  }

  function keepCopy(index: number) {
    keep = index;
    plan = null;
  }

  function setChoice(next: MergeChoice) {
    choice = next;
    plan = null;
  }

  /** Drops the current group from the list. */
  function forget() {
    const first = group?.copies[0];
    if (groups && first) {
      groups = forgetGroup(groups, first.book.id);
      pick(Math.min(selected, Math.max(groups.length - 1, 0)));
    }
  }

  async function run(label: string, job: () => Promise<void>) {
    if (busy) {
      return;
    }
    busy = label;
    notice = null;
    try {
      await job();
    } catch (error) {
      notice = { text: errorMessage(error), error: true };
    } finally {
      busy = null;
    }
  }

  function preview() {
    const ids = group && mergeIds(group, keep);
    if (ids) {
      run("Preparing the merge…", async () => {
        plan = await planMerge(ids.keep, ids.others, choice.action);
      });
    }
  }

  function merge() {
    const ids = group && mergeIds(group, keep);
    if (ids && plan) {
      run("Merging…", async () => {
        const merged = await mergeBooks(ids.keep, ids.others, choice.action);
        changed = true;
        forget();
        notice = {
          text: `Merged ${plural(merged.removed.length, "book")} into “${titleOf(merged.metadata)}”.`,
          error: false,
        };
      });
    }
  }

  function keepBoth() {
    forget();
    notice = { text: "Kept both: the group comes back at the next scan.", error: false };
  }

  function dismiss() {
    const ids = group?.copies.map((copy) => copy.book.id);
    if (ids) {
      run("Marking as not duplicates…", async () => {
        await dismissDuplicates(ids);
        forget();
        notice = { text: `${plural(ids.length, "book")} marked as not duplicates.`, error: false };
      });
    }
  }

  onMount(() => {
    if (groups === null) {
      scan();
    }
  });
</script>

<Modal title="Duplicates" wide busy={busy !== null || scanning} onclose={() => onclose(changed)}>
  {#if progress}
    {const stage = $derived(scanStage(progress))}
    <p>{stage.text}</p>
    <progress max="1" value={stage.share}></progress>
  {:else if groups === null}
    <p class="muted">No scan yet.</p>
  {:else if groups.length === 0}
    <p>No duplicates found.</p>
  {:else}
    <div class="screen">
      <ol class="groups" aria-label="Groups">
        {#each groups as each, index (each.copies.map((copy) => copy.book.id).join(","))}
          <li>
            <button type="button" class={{ current: index === selected }} aria-current={index === selected} onclick={() => pick(index)}>
              <span class="title">{titleOf(each.copies[0]?.book.metadata ?? { title: null })}</span>
              <span class={["small", confidenceKind(each.confidence)]}>{confidenceName(each)}</span>
              <span class="muted small">{plural(each.copies.length, "copy")}</span>
            </button>
          </li>
        {/each}
      </ol>
      {#if group}
        <section class="copies" aria-label="Copies">
          <p class={confidenceKind(group.confidence)}>{confidenceName(group)}</p>
          {#each group.copies as copy, index (copy.book.id)}
            <article class={{ kept: index === keep }}>
              <label class="choice">
                <input type="radio" name="keep" checked={index === keep} disabled={busy !== null} onchange={() => keepCopy(index)} />
                <strong>{titleOf(copy.book.metadata)}</strong>
                {#if index === 0}<span class="badge recommended">recommended</span>{/if}
                <span class="muted">score {copy.quality.score}</span>
              </label>
              <p class="muted small">{copyFacts(copy).join(" · ")}</p>
              {#each copy.book.files as file (file.path)}
                <p class="muted small path">{relativePath(file.path, root)}{#if file.missing}<span class="badge missing">missing</span>{/if}</p>
              {/each}
              <ul class="reasons">
                {#each copy.quality.reasons as reason, position (position)}
                  {const points = $derived(pointsLabel(group.points[index]?.[position] ?? 0))}
                  <li><span class={["points", points.kind]}>{points.text}</span>{reasonText(reason)}</li>
                {/each}
              </ul>
            </article>
          {/each}

          <fieldset disabled={busy !== null}>
            <legend>Merge the others into the kept copy</legend>
            {#each MERGE_CHOICES as each (each.key)}
              <label><input type="radio" name="merge" checked={choice.key === each.key} onchange={() => setChoice(each)} /> {each.label}</label>
            {/each}
          </fieldset>
          {#if plan}
            <div class="plan">
              <p>Merge {plural(plan.removed.length, "book")} into “{titleOf(plan.metadata)}”?</p>
              <ul>
                {#each mergeFacts(plan) as fact (fact)}
                  <li class="muted">{fact}</li>
                {/each}
              </ul>
            </div>
          {/if}
        </section>
      {/if}
    </div>
  {/if}
  {#if busy}
    <p class="muted">{busy}</p>
  {:else if notice}
    <p class={notice.error ? "error" : "success"}>{notice.text}</p>
  {/if}

  {#snippet actions()}
    <button type="button" disabled={busy !== null || scanning} onclick={scan}>Scan again</button>
    <span class="spacer"></span>
    {#if group}
      <button type="button" disabled={busy !== null} title="Leave them apart until the next scan" onclick={keepBoth}>Keep both</button>
      <button type="button" disabled={busy !== null} title="They are different books: never group them again" onclick={dismiss}
        >Not duplicates</button
      >
      {#if plan}
        <button type="button" disabled={busy !== null} onclick={() => (plan = null)}>Back</button>
        <button type="button" class="primary" disabled={busy !== null} onclick={merge}>Merge</button>
      {:else}
        <button type="button" class="primary" disabled={busy !== null} onclick={preview}>Merge…</button>
      {/if}
    {:else}
      <button type="button" class="primary" disabled={scanning} onclick={() => onclose(changed)}>Close</button>
    {/if}
  {/snippet}
</Modal>

<style>
  .screen {
    display: grid;
    grid-template-columns: minmax(14rem, 1fr) 2fr;
    gap: 1rem;
  }

  .groups {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: 62vh;
    overflow: auto;
    border: 1px solid var(--border);
    border-radius: 4px;
  }

  .groups button {
    display: flex;
    flex-direction: column;
    width: 100%;
    border: none;
    border-radius: 0;
    background: none;
    padding: 0.35rem 0.5rem;
    text-align: left;
  }

  .groups button.current {
    background: var(--selection);
  }

  .title {
    overflow-wrap: anywhere;
  }

  .copies {
    max-height: 62vh;
    overflow: auto;
  }

  .copies > p:first-child {
    margin-top: 0;
  }

  article {
    margin-bottom: 0.6rem;
    padding: 0.4rem 0.6rem;
    border: 1px solid var(--border);
    border-radius: 4px;
  }

  article.kept {
    border-color: var(--accent);
  }

  .choice {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: baseline;
  }

  article p {
    margin: 0.15rem 0;
  }

  .path {
    overflow-wrap: anywhere;
  }

  .reasons {
    list-style: none;
    margin: 0.3rem 0 0;
    padding: 0;
    font-size: 0.85rem;
  }

  .points {
    display: inline-block;
    min-width: 2.5rem;
    font-variant-numeric: tabular-nums;
  }

  .badge.recommended {
    color: var(--success);
  }

  fieldset {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    border: 1px solid var(--border);
    border-radius: 4px;
  }

  .plan ul {
    margin: 0;
    padding-left: 1.2rem;
  }

  .small {
    font-size: 0.8rem;
  }

  .accent {
    color: var(--accent);
  }

  progress {
    width: 100%;
  }

  .spacer {
    flex: 1;
  }
</style>
