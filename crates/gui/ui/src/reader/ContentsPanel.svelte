<!-- Table of contents: entries indented by depth, the one being read marked;
     entries outside the reading order are not clickable. -->
<script lang="ts">
  import type { TocEntry } from "../lib/api";
  import { currentEntry } from "../lib/reader";
  import { properties } from "../lib/style";

  let {
    toc,
    chapter,
    onpick,
  }: { toc: TocEntry[]; chapter: number; onpick: (chapter: number, fragment: string | null) => void } = $props();

  const current = $derived(currentEntry(toc, chapter));
</script>

{#if toc.length === 0}
  <p class="muted">This book has no table of contents.</p>
{:else}
  <ol class="toc">
    {#each toc as entry, index (index)}
      {const target = $derived(entry.chapter)}
      <li {@attach properties({ "--depth": entry.depth })}>
        {#if target === null}
          <span class="muted">{entry.label}</span>
        {:else}
          <button type="button" class={{ current: index === current }} onclick={() => onpick(target, entry.fragment)}
            >{entry.label}</button
          >
        {/if}
      </li>
    {/each}
  </ol>
{/if}

<style>
  .toc {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  li {
    padding-left: calc(var(--depth, 0) * 1em);
  }

  button {
    display: block;
    width: 100%;
    text-align: left;
    border: none;
    background: none;
    padding: 0.2rem 0.3rem;
  }

  button.current {
    color: var(--accent);
    font-weight: 600;
  }
</style>
