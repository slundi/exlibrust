<!-- Display settings of the reader: text size, column width, margins,
     pages or scrolling (kept for the next books). -->
<script lang="ts">
  import { FONT_SIZES, MARGINS, type ReaderSettings, WIDTHS, changeFont, changeMargin, changeWidth } from "../lib/reader";

  let { settings = $bindable(), defaults }: { settings: ReaderSettings; defaults: ReaderSettings } = $props();
</script>

<dl class="settings">
  <dt>Text size</dt>
  <dd>
    <button type="button" aria-label="Smaller text" disabled={settings.fontSize <= FONT_SIZES.min} onclick={() => (settings = changeFont(settings, -1))}>A−</button>
    <span>{settings.fontSize} px</span>
    <button type="button" aria-label="Larger text" disabled={settings.fontSize >= FONT_SIZES.max} onclick={() => (settings = changeFont(settings, 1))}>A+</button>
  </dd>
  <dt>Width</dt>
  <dd>
    <button type="button" aria-label="Narrower column" disabled={settings.width === WIDTHS.min} onclick={() => (settings = changeWidth(settings, -1))}>−</button>
    <span>{settings.width === 0 ? "full" : `${settings.width} characters`}</span>
    <button type="button" aria-label="Wider column" disabled={settings.width === 0} onclick={() => (settings = changeWidth(settings, 1))}>+</button>
  </dd>
  <dt>Margins</dt>
  <dd>
    <button type="button" aria-label="Smaller margins" disabled={settings.margin <= MARGINS.min} onclick={() => (settings = changeMargin(settings, -1))}>−</button>
    <span>{settings.margin} characters</span>
    <button type="button" aria-label="Larger margins" disabled={settings.margin >= MARGINS.max} onclick={() => (settings = changeMargin(settings, 1))}>+</button>
  </dd>
  <dt>Layout</dt>
  <dd class="layout">
    <label><input type="radio" bind:group={settings.mode} value="pages" /> Pages</label>
    <label><input type="radio" bind:group={settings.mode} value="scroll" /> Scrolling</label>
  </dd>
</dl>
<button type="button" onclick={() => (settings = { ...defaults })}>Reset to the configuration</button>

<style>
  .settings {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 0.5rem 0.8rem;
    align-items: center;
    margin: 0 0 1rem;
  }

  dd {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    margin: 0;
  }

  dd span {
    min-width: 6rem;
    text-align: center;
    font-size: 0.85rem;
  }

  .layout {
    flex-direction: column;
    align-items: flex-start;
  }
</style>
