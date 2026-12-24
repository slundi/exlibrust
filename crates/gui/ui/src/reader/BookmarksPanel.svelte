<!-- Bookmarks of the book in reading order: jump, remove, add one here. -->
<script lang="ts">
  import type { Bookmark } from "../lib/api";
  import { formatDate } from "../lib/format";

  let {
    bookmarks,
    titleOf,
    onadd,
    onpick,
    onremove,
  }: {
    bookmarks: Bookmark[];
    titleOf: (chapter: number) => string;
    onadd: () => void;
    onpick: (bookmark: Bookmark) => void;
    onremove: (bookmark: Bookmark) => void;
  } = $props();
</script>

<button type="button" class="primary add" title="Add a bookmark here (Ctrl+D)" onclick={onadd}>Add a bookmark here</button>
{#if bookmarks.length === 0}
  <p class="muted">No bookmarks yet.</p>
{:else}
  <ol class="marks">
    {#each bookmarks as bookmark (bookmark.id)}
      <li>
        <button type="button" class="jump" onclick={() => onpick(bookmark)}>
          <span>{bookmark.label}</span>
          <span class="muted small">{titleOf(bookmark.position.chapter)} · {formatDate(bookmark.created_at)}</span>
        </button>
        <button type="button" class="remove" aria-label="Remove the bookmark {bookmark.label}" onclick={() => onremove(bookmark)}
          >×</button
        >
      </li>
    {/each}
  </ol>
{/if}

<style>
  .add {
    width: 100%;
    margin-bottom: 0.6rem;
  }

  .marks {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  li {
    display: flex;
    align-items: flex-start;
    border-bottom: 1px solid var(--border);
  }

  .jump {
    flex: 1;
    display: flex;
    flex-direction: column;
    text-align: left;
    border: none;
    background: none;
    padding: 0.3rem;
    font-size: 0.85rem;
  }

  .small {
    font-size: 0.75rem;
  }

  .remove {
    border: none;
    background: none;
  }
</style>
