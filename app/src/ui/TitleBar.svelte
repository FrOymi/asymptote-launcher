<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { win } from "../lib/api";
  import { t } from "../lib/i18n.svelte";
</script>

<header data-tauri-drag-region>
  <svg viewBox="0 0 24 24" aria-hidden="true">
    <path class="upper" d="M5 0C5.6 6.4 9 9.2 24 9.7" />
    <path d="M5 24C5.6 17.6 9 14.8 24 14.3" />
  </svg>
  <span>Asymptote</span>
  {#if app.info?.os !== "osx"}
    <div class="controls">
      <button aria-label={t().minimize} onclick={win.minimize}><svg viewBox="0 0 10 10"><path d="M0 5h10" /></svg></button>
      <button aria-label={t().maximize} onclick={win.toggleMaximize}><svg viewBox="0 0 10 10"><path d="M.5.5h9v9h-9z" /></svg></button>
      <button class="close" aria-label={t().close} onclick={win.close}><svg viewBox="0 0 10 10"><path d="M0 0l10 10M10 0L0 10" /></svg></button>
    </div>
  {/if}
</header>

<style>
  header { display: flex; align-items: center; gap: 9px; height: var(--bar); padding-left: 20px; }
  header > * { pointer-events: none; }
  header > svg { width: 18px; height: 18px; fill: none; stroke: var(--ink); stroke-width: 1.8; }
  .upper { stroke: var(--accent); }
  span { font: 560 21px / 1 var(--font-display); }
  .controls { display: flex; height: 100%; margin-left: auto; pointer-events: auto; }
  .controls button { width: 46px; height: 100%; display: grid; place-items: center; }
  .controls button:hover { background: var(--glass-strong); }
  .controls .close:hover { background: #c93a20; color: #fff; }
  .controls button:focus-visible { outline-offset: -3px; }
  .controls svg { width: 10px; height: 10px; fill: none; stroke: currentColor; }
</style>
