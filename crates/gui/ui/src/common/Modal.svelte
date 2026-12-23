<!-- A modal dialog (native <dialog>: focus kept inside, Escape closes unless
     `busy`). -->
<script lang="ts">
  import type { Snippet } from "svelte";

  let {
    title,
    busy = false,
    wide = false,
    onclose,
    children,
    actions,
  }: {
    title: string;
    busy?: boolean;
    wide?: boolean;
    onclose: () => void;
    children: Snippet;
    actions?: Snippet;
  } = $props();

  let dialog: HTMLDialogElement | undefined = $state();

  $effect(() => {
    dialog?.showModal();
  });
</script>

<dialog
  bind:this={dialog}
  class={{ wide }}
  aria-label={title}
  oncancel={(event) => {
    event.preventDefault();
    if (!busy) {
      onclose();
    }
  }}
>
  <header>
    <h2>{title}</h2>
    <button type="button" class="close" aria-label="Close" disabled={busy} onclick={onclose}>×</button>
  </header>
  <div class="body">
    {@render children()}
  </div>
  {#if actions}
    <footer>{@render actions()}</footer>
  {/if}
</dialog>

<style>
  dialog {
    width: min(36rem, 90vw);
    max-height: 85vh;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg);
    color: var(--fg);
    display: flex;
    flex-direction: column;
  }

  dialog:not([open]) {
    display: none;
  }

  dialog.wide {
    width: min(60rem, 94vw);
  }

  dialog::backdrop {
    background: rgb(0 0 0 / 40%);
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0.6rem 1rem;
    border-bottom: 1px solid var(--border);
  }

  h2 {
    margin: 0;
    font-size: 1.1rem;
  }

  .close {
    border: none;
    background: none;
    font-size: 1.3rem;
    line-height: 1;
  }

  .body {
    padding: 1rem;
    overflow: auto;
  }

  footer {
    display: flex;
    justify-content: flex-end;
    gap: 0.5rem;
    padding: 0.6rem 1rem;
    border-top: 1px solid var(--border);
  }
</style>
