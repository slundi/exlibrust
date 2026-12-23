<!-- A core `Document` (a synopsis here, chapters in the reader) rendered
     block by block as text: never raw HTML. Web links call `onlink`; other
     links and images without a resolver show as text. -->
<script lang="ts">
  import type { Document } from "../lib/api";
  import { blockIndent, blockTag, inlineClass, isWebLink } from "../lib/document";
  import { properties } from "../lib/style";

  let {
    document,
    image = () => null,
    onlink,
  }: {
    document: Document;
    /** URL of an image href, `null` to show its alternative text. */
    image?: (href: string) => string | null;
    onlink?: (href: string) => void;
  } = $props();
</script>

<div class="document">
  {#each document.blocks as block, index (index)}
    {const tag = $derived(blockTag(block.kind))}
    {#if typeof block.kind === "object" && "image" in block.kind}
      {const source = $derived(image(block.kind.image.href))}
      <figure {@attach properties(blockIndent(block))}>
        {#if source}
          <img src={source} alt={block.kind.image.alt} />
        {:else if block.kind.image.alt}
          <span class="muted">[{block.kind.image.alt}]</span>
        {/if}
      </figure>
    {:else if typeof block.kind === "object" && "table" in block.kind}
      <table {@attach properties(blockIndent(block))}>
        <tbody>
          {#each block.kind.table.rows as row, rowIndex (rowIndex)}
            <tr>
              {#each row.cells as cell, cellIndex (cellIndex)}
                {#if row.header}<th>{cell}</th>{:else}<td>{cell}</td>{/if}
              {/each}
            </tr>
          {/each}
        </tbody>
      </table>
    {:else if tag === "hr"}
      <hr />
    {:else}
      <svelte:element
        this={tag === "li" ? "p" : tag}
        class={["block", tag === "li" && "item"]}
        {@attach properties(blockIndent(block))}
      >
        {#if typeof block.kind === "object" && "list_item" in block.kind}
          <span class="marker">{block.kind.list_item.marker ?? "•"}</span>
        {/if}
        {#each block.content as inline, inlineIndex (inlineIndex)}
          {#if inline.link && isWebLink(inline.link) && onlink}
            {const href = $derived(inline.link)}
            <button type="button" class={["link", inlineClass(inline.style)]} title={href} onclick={() => onlink(href)}
              >{inline.text}</button
            >
          {:else}
            <span class={inlineClass(inline.style)}>{inline.text}</span>
          {/if}
        {/each}
      </svelte:element>
    {/if}
  {/each}
  {#if document.truncated}
    <p class="muted">…</p>
  {/if}
</div>

<style>
  .document {
    overflow-wrap: anywhere;
  }

  .document > :global(*) {
    margin: 0 0 0.6em calc(var(--list-depth, 0) * 1.2em + var(--quote-depth, 0) * 1.2em);
  }

  .document > :global(*:not(.item)) {
    padding-left: calc(var(--quote-depth, 0) * 0.6em);
  }

  pre {
    white-space: pre-wrap;
    font-family: ui-monospace, monospace;
  }

  .marker {
    display: inline-block;
    min-width: 1.2em;
    color: var(--muted);
  }

  table {
    border-collapse: collapse;
  }

  th,
  td {
    border: 1px solid var(--border);
    padding: 0.15em 0.4em;
  }

  figure img {
    max-width: 100%;
  }

  .bold {
    font-weight: bold;
  }

  .italic {
    font-style: italic;
  }

  .code {
    font-family: ui-monospace, monospace;
  }

  .strike {
    text-decoration: line-through;
  }

  .underline {
    text-decoration: underline;
  }

  .sup {
    vertical-align: super;
    font-size: 0.8em;
  }

  .sub {
    vertical-align: sub;
    font-size: 0.8em;
  }

  .link {
    border: none;
    background: none;
    padding: 0;
    color: var(--accent);
    text-decoration: underline;
    cursor: pointer;
  }
</style>
