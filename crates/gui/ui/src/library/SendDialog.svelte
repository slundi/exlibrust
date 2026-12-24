<!-- Sends one book to an e-reader: the readers found (refreshed on demand),
     per-send options (optimise images, send again), the EPUB images to keep
     (all / none / cover only, or picked on a checklist with thumbnails), the
     size estimate following the choice with a "does not fit" warning, then
     the progress of the send. -->
<script lang="ts">
  import { onMount } from "svelte";

  import Modal from "../common/Modal.svelte";
  import {
    type BookId,
    type BookImage,
    type Device,
    type Estimate,
    type ImageChoice,
    type SendOptions,
    type SendProgress,
    bookImageUrl,
    bookImages,
    devices,
    estimateSend,
    sendBook,
  } from "../lib/api";
  import {
    ALL_IMAGES,
    COVER_ONLY,
    NO_IMAGES,
    canSend,
    deviceFacts,
    estimateLine,
    imageChoiceLabel,
    keepsImage,
    keptBytes,
    sendStage,
    sentText,
    toggleImage,
  } from "../lib/devices";
  import { errorMessage, formatSize } from "../lib/format";
  import { Latest, debounce } from "../lib/latest";

  let {
    id,
    title,
    onclose,
  }: {
    id: BookId;
    title: string;
    /** The status line text once something was sent, and whether it is an error. */
    onclose: (notice: { text: string; error: boolean } | null) => void;
  } = $props();

  let list = $state.raw<Device[] | null>(null);
  let chosen = $state(0);
  let options: SendOptions = $state({ optimise: true, images: ALL_IMAGES, force: false });
  let images = $state.raw<BookImage[]>([]);
  let choosing = $state(false);
  /** Images without a thumbnail (SVG, undecodable). */
  let broken = $state.raw(new Set<string>());
  let estimate = $state.raw<Estimate | null>(null);
  let progress = $state.raw<SendProgress | null>(null);
  let done: { text: string; error: boolean } | null = $state(null);
  let failure: string | null = $state(null);
  const estimates = new Latest();

  const device = $derived(list?.[chosen] ?? null);
  const line = $derived(estimate ? estimateLine(estimate, options.force) : null);
  const sending = $derived(progress !== null && done === null);
  const kept = $derived(keptBytes(options.images, images));

  async function refresh() {
    list = null;
    estimate = null;
    failure = null;
    try {
      list = await devices();
      chosen = Math.min(chosen, Math.max(list.length - 1, 0));
      reestimate();
    } catch (error) {
      list = [];
      failure = errorMessage(error);
    }
  }

  async function reestimate() {
    const generation = estimates.next();
    estimate = null;
    if (!device) {
      return;
    }
    try {
      const answer = await estimateSend(id, device, $state.snapshot(options));
      if (estimates.isCurrent(generation)) {
        estimate = answer;
      }
    } catch (error) {
      if (estimates.isCurrent(generation)) {
        failure = errorMessage(error);
      }
    }
  }

  const reestimateLater = debounce(reestimate, 250);

  function choose(index: number) {
    chosen = index;
    reestimate();
  }

  function setImages(choice: ImageChoice) {
    options.images = choice;
    reestimateLater();
  }

  async function send() {
    if (!device || sending) {
      return;
    }
    const target = device;
    failure = null;
    progress = { stage: "preparing", done: 0, total: 0 };
    try {
      const sent = await sendBook(id, target, $state.snapshot(options), (update) => (progress = update));
      done = { text: sentText(sent, target), error: false };
    } catch (error) {
      done = { text: errorMessage(error), error: true };
    }
  }

  /** The last part of an entry name. */
  const baseName = (name: string): string => name.slice(name.lastIndexOf("/") + 1);

  onMount(() => {
    refresh();
    bookImages(id)
      .then((found) => (images = found))
      .catch((error: unknown) => (failure = errorMessage(error)));
  });
</script>

<Modal title="Send “{title}”" wide={choosing} busy={sending} onclose={() => onclose(done)}>
  {#if list === null}
    <p class="muted">Looking for e-readers…</p>
  {:else if list.length === 0}
    <p>No e-reader found. Connect one (USB mass storage) or add a profile with a <code>path</code> in <code>[devices]</code>, then refresh.</p>
  {:else}
    <fieldset class="devices" disabled={sending || done !== null}>
      <legend>E-reader</legend>
      {#each list as each, index (each.key)}
        <label>
          <input type="radio" name="device" checked={index === chosen} onchange={() => choose(index)} />
          <span>{each.label}</span>
          <span class="muted small">{deviceFacts(each).join(" · ")}</span>
        </label>
      {/each}
    </fieldset>
  {/if}

  <fieldset class="options" disabled={sending || done !== null}>
    <legend>Options</legend>
    <label>
      <input type="checkbox" bind:checked={options.optimise} onchange={reestimate} />
      Optimise images for the screen (resize, grey, re-encode)
    </label>
    <label>
      <input type="checkbox" bind:checked={options.force} />
      Send again even if the e-reader has this version
    </label>
    {#if images.length > 0}
      <div class="images">
        <span>Images: {imageChoiceLabel(options.images, images)}</span>
        <button type="button" onclick={() => setImages(ALL_IMAGES)}>All</button>
        <button type="button" onclick={() => setImages(NO_IMAGES)}>None</button>
        <button type="button" onclick={() => setImages(COVER_ONLY)}>Cover only</button>
        <button type="button" aria-expanded={choosing} onclick={() => (choosing = !choosing)}>{choosing ? "Hide" : "Choose…"}</button>
      </div>
    {/if}
  </fieldset>

  {#if choosing && images.length > 0}
    <p class="muted small">{formatSize(kept.kept)} of {formatSize(kept.total)} of images kept.</p>
    <ul class="checklist" aria-label="Images">
      {#each images as image (image.name)}
        <li>
          <label class={{ dropped: !keepsImage(options.images, image) }}>
            {#if broken.has(image.name)}
              <span class="thumbnail muted small">no preview</span>
            {:else}
              <img
                class="thumbnail"
                src={bookImageUrl(id, image.name)}
                alt=""
                loading="lazy"
                decoding="async"
                onerror={() => (broken = new Set([...broken, image.name]))}
              />
            {/if}
            <span class="name">
              <input
                type="checkbox"
                checked={keepsImage(options.images, image)}
                disabled={sending || done !== null}
                onchange={() => setImages(toggleImage(options.images, images, image))}
              />
              {baseName(image.name)}
            </span>
            <span class="muted small">{formatSize(image.size)}{#if image.cover}<span class="badge">cover</span>{/if}</span>
          </label>
        </li>
      {/each}
    </ul>
  {/if}

  {#if device}
    {#if estimate?.problem}
      <p class="error">{estimate.problem}</p>
    {:else if line}
      <p>
        {line.size}
        {#each line.remarks as remark (remark.text)}
          <span class={remark.kind}> · {remark.text}</span>
        {/each}
      </p>
    {:else if !done}
      <p class="muted">Estimating the size…</p>
    {/if}
  {/if}

  {#if done}
    <p class={done.error ? "error" : "success"}>{done.text}</p>
  {:else if progress}
    {const stage = $derived(sendStage(progress))}
    <p>{stage.text}</p>
    <progress max="1" value={stage.share}></progress>
  {/if}
  {#if failure}
    <p class="error">{failure}</p>
  {/if}

  {#snippet actions()}
    {#if done}
      <button type="button" class="primary" onclick={() => onclose(done)}>Close</button>
    {:else}
      <button type="button" disabled={sending} onclick={refresh}>Refresh</button>
      <span class="spacer"></span>
      <button type="button" disabled={sending} onclick={() => onclose(null)}>Cancel</button>
      <button type="button" class="primary" disabled={sending || !canSend(estimate, options.force)} onclick={send}>Send</button>
    {/if}
  {/snippet}
</Modal>

<style>
  fieldset {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    margin: 0 0 0.8rem;
    border: 1px solid var(--border);
    border-radius: 4px;
  }

  .devices label {
    display: flex;
    gap: 0.5rem;
    align-items: baseline;
  }

  .images {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    align-items: center;
  }

  .images span {
    margin-right: 0.4rem;
  }

  .checklist {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(8rem, 1fr));
    gap: 0.6rem;
    max-height: 45vh;
    overflow: auto;
    margin: 0 0 0.8rem;
    padding: 0;
    list-style: none;
  }

  .checklist label {
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
    padding: 0.3rem;
    border: 1px solid var(--border);
    border-radius: 4px;
    cursor: pointer;
  }

  .checklist label.dropped .thumbnail {
    opacity: 0.35;
  }

  .thumbnail {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 100%;
    height: 7rem;
    object-fit: contain;
    background: var(--placeholder);
  }

  .name {
    overflow-wrap: anywhere;
    font-size: 0.85rem;
  }

  .small {
    font-size: 0.8rem;
  }

  .badge {
    margin-left: 0.3rem;
  }

  progress {
    width: 100%;
  }

  .spacer {
    flex: 1;
  }
</style>
