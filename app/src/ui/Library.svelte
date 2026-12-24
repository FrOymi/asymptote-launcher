<!-- Левая колонка: сборки и установленные версии. -->
<script lang="ts">
  import { app, type Entry } from "../lib/app.svelte";
  import { t } from "../lib/i18n.svelte";

  function status(entry: Entry): string {
    if (entry.target in app.starting) return t().library.starting;
    if (app.running[entry.target] !== undefined) return t().library.running;
    const job = app.jobs[entry.target];
    if (job) return `${Math.floor(app.progress(job) * 100)}%`;
    if (entry.build) return entry.versionId;
    return entry.installed ? "" : t().library.notInstalled;
  }
</script>

{#snippet row(entry: Entry)}
  {@const active = (app.screen === "home" || app.screen === "content") && app.current?.target === entry.target}
  <button class={["row", { active }]} aria-current={active} onclick={() => app.select(entry.target)}>
    <span class="title">{entry.title}</span>
    <span class={["status", { live: entry.target in app.running || entry.target in app.jobs }]}>{status(entry)}</span>
  </button>
{/snippet}

<nav aria-label={t().library.label}>
  {#if app.buildEntries.length}
    <h2>{t().library.builds}</h2>
    {#each app.buildEntries as entry (entry.target)}{@render row(entry)}{/each}
  {/if}
  {#if app.versionEntries.length}
    <h2>{t().library.versions}</h2>
    {#each app.versionEntries as entry (entry.target)}{@render row(entry)}{/each}
  {/if}
</nav>
<div class="foot">
  <button class={["row", { active: app.screen === "add" }]} onclick={() => (app.screen = "add")}>
    <svg class="icon" viewBox="0 0 16 16" aria-hidden="true"><path d="M8 2.5v11M2.5 8h11" /></svg>{t().library.add}
  </button>
  <button class="row" onclick={() => (app.screen = "settings")}>
    <svg class="icon" viewBox="0 0 16 16" aria-hidden="true"><path d="M1.5 4.5h6M11.5 4.5h3M1.5 11.5h3M8.5 11.5h6" /><circle cx="9.5" cy="4.5" r="2" /><circle cx="6.5" cy="11.5" r="2" /></svg>{t().library.settings}
  </button>
</div>

<style>
  nav { flex: 1; min-height: 0; overflow-y: auto; padding: 8px 0 16px; }
  h2 { padding: 12px 20px 8px; }
  .row + h2 { padding-top: 28px; }
  .row {
    display: flex; align-items: baseline; justify-content: space-between; gap: 12px;
    width: 100%; padding: 8px 20px; text-align: left;
  }
  .row:hover { background: var(--glass); }
  .row:focus-visible { outline-offset: -3px; }
  .active, .active:hover { background: linear-gradient(90deg, var(--tint-strong), transparent); box-shadow: inset 1px 0 var(--accent); }
  .active .title { font-weight: 600; }
  .title { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .status { flex: none; font-size: var(--text-s); color: var(--muted); font-variant-numeric: tabular-nums; }
  .active .status { color: inherit; }
  .status.live { color: var(--label); }
  .foot .row { justify-content: flex-start; align-items: center; }
  .foot { padding: 8px 0; border-top: 1px solid var(--edge); }
</style>
