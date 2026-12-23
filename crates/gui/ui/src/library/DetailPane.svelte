<!-- Detail pane of the book under the cursor: cover, metadata (locked
     fields marked), files and synopsis (a parsed Document, never HTML). -->
<script lang="ts">
  import Cover from "../common/Cover.svelte";
  import DocumentView from "../common/DocumentView.svelte";
  import type { BookDetail, FieldName } from "../lib/api";
  import { authorsLabel, formatDate, formatSize, plural, seriesLabel, titleOf } from "../lib/format";

  let {
    detail,
    coverVersion,
    selectedCount,
    onlink,
  }: {
    detail: BookDetail | null;
    coverVersion: number;
    selectedCount: number;
    onlink: (url: string) => void;
  } = $props();

  const book = $derived(detail?.book);
  const metadata = $derived(book?.metadata);
  const rows = $derived<[string, string, FieldName | null][]>(
    metadata && book
      ? [
          ["Authors", authorsLabel(metadata.authors), "authors"],
          ["Series", seriesLabel(metadata.series, metadata.series_index), "series"],
          ["Year", metadata.year === null ? "" : String(metadata.year), "year"],
          ["Language", metadata.language ?? "", "language"],
          ["Publisher", metadata.publisher ?? "", "publisher"],
          ["ISBN", metadata.isbn ?? "", "isbn"],
          ["Tags", metadata.tags.join(", "), "tags"],
          ["Kind", book.media_kind, null],
          ["Added", formatDate(book.added_at), null],
        ]
      : [],
  );
</script>

<aside class="detail">
  {#if selectedCount > 1}
    <p class="muted selected">{plural(selectedCount, "book")} selected</p>
  {/if}
  {#if book && metadata}
    <div class="cover">
      <Cover id={book.id} version={coverVersion} title={titleOf(metadata)} />
    </div>
    <h2>
      {titleOf(metadata)}
      {#if book.locked.includes("title")}<span class="badge locked" title="Locked: kept on metadata updates">locked</span>{/if}
    </h2>
    <dl>
      {#each rows as [label, value, field] (label)}
        {#if value}
          <dt>{label}</dt>
          <dd>
            {value}
            {#if field && book.locked.includes(field)}<span class="badge locked" title="Locked: kept on metadata updates">locked</span>{/if}
          </dd>
        {/if}
      {/each}
    </dl>
    <h3>Files</h3>
    <ul class="files">
      {#each book.files as file (file.path)}
        <li>
          <span class="path" title={file.path}>{file.path}</span>
          <span class="muted">{file.format} · {formatSize(file.size)}{file.managed ? "" : " · outside the library"}</span>
          {#if file.missing}<span class="badge missing">missing</span>{/if}
        </li>
      {/each}
    </ul>
    {#if detail?.synopsis}
      <h3>
        Synopsis
        {#if book.locked.includes("synopsis")}<span class="badge locked" title="Locked: kept on metadata updates">locked</span>{/if}
      </h3>
      <DocumentView document={detail.synopsis} {onlink} />
    {/if}
  {:else if selectedCount === 0}
    <p class="muted">Select a book to see its details.</p>
  {/if}
</aside>

<style>
  .detail {
    height: 100%;
    box-sizing: border-box;
    overflow-y: auto;
    padding: 1rem;
    border-left: 1px solid var(--border);
    background: var(--panel);
  }

  .selected {
    margin-top: 0;
  }

  .cover {
    width: 160px;
    height: 240px;
    margin: 0 auto 0.8rem;
  }

  h2 {
    font-size: 1.15rem;
    margin: 0 0 0.6rem;
  }

  h3 {
    font-size: 0.95rem;
    margin: 1rem 0 0.4rem;
  }

  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 0.15rem 0.8rem;
    margin: 0;
  }

  dt {
    color: var(--muted);
  }

  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .files {
    list-style: none;
    padding: 0;
    margin: 0;
  }

  .files li {
    display: flex;
    flex-direction: column;
    margin-bottom: 0.4rem;
  }

  .path {
    overflow-wrap: anywhere;
    font-size: 0.85rem;
  }
</style>
