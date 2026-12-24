<!-- Search in the book (core search, as you type): results with their
     chapter, Enter / F3 for the next one, Shift for the previous one. -->
<script lang="ts">
  import { onMount } from "svelte";

  import type { SearchHit } from "../lib/api";
  import { plural } from "../lib/format";

  let {
    query = $bindable(),
    hits,
    selected,
    searching,
    titleOf,
    onsearch,
    onpick,
  }: {
    query: string;
    hits: SearchHit[];
    selected: number;
    searching: boolean;
    titleOf: (chapter: number) => string;
    onsearch: (query: string) => void;
    onpick: (index: number) => void;
  } = $props();

  let input: HTMLInputElement | undefined = $state();

  onMount(() => {
    input?.focus();
    input?.select();
  });

  function onkeydown(event: KeyboardEvent) {
    if ((event.key === "Enter" || event.key === "F3") && hits.length > 0) {
      event.preventDefault();
      const step = event.shiftKey ? -1 : 1;
      onpick((selected + step + hits.length) % hits.length);
    }
  }
</script>

<input
  type="search"
  placeholder="Search the book"
  aria-label="Search the book"
  bind:this={input}
  bind:value={query}
  oninput={() => onsearch(query)}
  {onkeydown}
/>
<p class="muted count">
  {#if searching}Searching…{:else if query.trim()}{plural(hits.length, "match")}{/if}
</p>
<ol class="hits">
  {#each hits as hit, index (index)}
    <li>
      <button type="button" class={{ selected: index === selected }} onclick={() => onpick(index)}>
        <span class="chapter muted">{titleOf(hit.chapter)}</span>
        <span>{hit.snippet}</span>
      </button>
    </li>
  {/each}
</ol>

<style>
  input {
    width: 100%;
    box-sizing: border-box;
  }

  .count {
    margin: 0.3rem 0;
    font-size: 0.85rem;
  }

  .hits {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  button {
    display: flex;
    flex-direction: column;
    width: 100%;
    text-align: left;
    border: none;
    border-bottom: 1px solid var(--border);
    border-radius: 0;
    background: none;
    padding: 0.3rem;
    font-size: 0.85rem;
  }

  button.selected {
    background: var(--selection);
  }

  .chapter {
    font-size: 0.75rem;
  }
</style>
