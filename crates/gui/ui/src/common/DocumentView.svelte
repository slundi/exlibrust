<!-- A core `Document` (a synopsis, or a chapter in the reader) rendered block
     by block as text: never raw HTML. Each block carries `data-block` (its
     index) so the reader can measure and reach it. Links call `onlink`
     (web links only unless `links` is "all"); images without a resolver show
     their alternative text; `marks` highlights search matches. -->
<script lang="ts">
  import type { Document, Inline } from "../lib/api";
  import { blockIndent, blockTag, inlineClass, isWebLink } from "../lib/document";
  import { type Range, type Segment, splitInlines } from "../lib/highlight";
  import { properties } from "../lib/style";

  let {
    document,
    image = () => null,
    onlink,
    links = "web",
    marks,
    current = null,
  }: {
    document: Document;
    /** URL of an image href, `null` to show its alternative text. */
    image?: (href: string) => string | null;
    onlink?: (href: string) => void;
    /** Which links can be followed. */
    links?: "web" | "all";
    /** Search matches by block index. */
    marks?: ReadonlyMap<number, readonly Range[]>;
    /** Block shown as the current search result. */
    current?: number | null;
  } = $props();

  const followable = (href: string | null): href is string =>
    href !== null && onlink !== undefined && (links === "all" || isWebLink(href));

  /** The parts of each inline, marked where a search matches. */
  function segments(content: Inline[], index: number): Segment[][] {
    const ranges = marks?.get(index);
    return ranges ? splitInlines(content, ranges) : content.map((inline) => [{ text: inline.text, marked: false }]);
  }
</script>

{#snippet text(parts: Segment[] | undefined)}
  {#each parts ?? [] as part, partIndex (partIndex)}{#if part.marked}<mark>{part.text}</mark>{:else}{part.text}{/if}{/each}
{/snippet}

<div class="document">
  {#each document.blocks as block, index (index)}
    {const tag = $derived(blockTag(block.kind))}
    {#if typeof block.kind === "object" && "image" in block.kind}
      {const source = $derived(image(block.kind.image.href))}
      <figure data-block={index} class={{ current: current === index }} {@attach properties(blockIndent(block))}>
        {#if source}
          <img src={source} alt={block.kind.image.alt} />
        {:else if block.kind.image.alt}
          <span class="muted">[{block.kind.image.alt}]</span>
        {/if}
      </figure>
    {:else if typeof block.kind === "object" && "table" in block.kind}
      <table data-block={index} class={{ current: current === index }} {@attach properties(blockIndent(block))}>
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
      <hr data-block={index} />
    {:else}
      {const parts = $derived(segments(block.content, index))}
      <svelte:element
        this={tag === "li" ? "p" : tag}
        data-block={index}
        class={["block", tag === "li" && "item", current === index && "current"]}
        {@attach properties(blockIndent(block))}
      >
        {#if typeof block.kind === "object" && "list_item" in block.kind}
          <span class="marker">{block.kind.list_item.marker ?? "•"}</span>
        {/if}
        {#each block.content as inline, inlineIndex (inlineIndex)}
          {#if followable(inline.link)}
            <button type="button" class={["link", inlineClass(inline.style)]} title={inline.link} onclick={() => inline.link && onlink?.(inline.link)}
              >{@render text(parts[inlineIndex])}</button
            >
          {:else}
            <span class={inlineClass(inline.style)}>{@render text(parts[inlineIndex])}</span>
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

  .document > :global(.current) {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
    border-radius: 2px;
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
    break-inside: avoid;
  }

  th,
  td {
    border: 1px solid var(--border);
    padding: 0.15em 0.4em;
  }

  figure {
    break-inside: avoid;
    text-align: center;
  }

  figure img {
    max-width: 100%;
    max-height: var(--image-height, none);
    object-fit: contain;
  }

  mark {
    background: var(--selection);
    color: inherit;
    border-radius: 2px;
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
    font: inherit;
    color: var(--accent);
    text-decoration: underline;
    cursor: pointer;
  }
</style>
