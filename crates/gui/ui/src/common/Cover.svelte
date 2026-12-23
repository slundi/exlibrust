<!-- A book's cover thumbnail from the `exlibrust:` scheme, or a placeholder
     with the title when the book has none (the request answers 404). -->
<script lang="ts">
  import { type BookId, coverUrl } from "../lib/api";

  let { id, version, title }: { id: BookId; version: number; title: string } = $props();

  const src = $derived(coverUrl(id, version));
  let failed: string | null = $state(null);
</script>

{#if failed === src}
  <div class="cover placeholder" aria-hidden="true"><span>{title}</span></div>
{:else}
  <img class="cover" {src} alt="" loading="lazy" decoding="async" onerror={() => (failed = src)} />
{/if}

<style>
  .cover {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: contain;
    border-radius: 3px;
  }

  .placeholder {
    display: flex;
    align-items: center;
    justify-content: center;
    box-sizing: border-box;
    padding: 0.6rem;
    background: var(--placeholder);
    color: var(--muted);
    text-align: center;
    font-size: 0.85rem;
    overflow: hidden;
    overflow-wrap: anywhere;
  }
</style>
