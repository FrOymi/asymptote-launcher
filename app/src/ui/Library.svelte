<!-- Левая колонка: сборки и установленные версии. -->
<script lang="ts">
  import { app, type Entry } from "../lib/app.svelte";

  function status(entry: Entry): string {
    if (entry.target in app.starting) return "запуск";
    if (app.running[entry.target] !== undefined) return "играет";
    const job = app.jobs[entry.target];
    if (job) return `${Math.floor(app.progress(job) * 100)}%`;
    if (entry.build) return entry.versionId;
    return entry.installed ? "" : "не скачана";
  }
</script>

{#snippet row(entry: Entry)}
  {@const active = app.screen === "home" && app.current?.target === entry.target}
  <button class={["row", { active }]} aria-current={active} onclick={() => app.select(entry.target)}>
    <span class="title">{entry.title}</span>
    <span class="status">{status(entry)}</span>
  </button>
{/snippet}

<nav aria-label="Мои версии">
  {#if app.buildEntries.length}
    <h2>Сборки</h2>
    {#each app.buildEntries as entry (entry.target)}{@render row(entry)}{/each}
  {/if}
  {#if app.versionEntries.length}
    <h2>Версии</h2>
    {#each app.versionEntries as entry (entry.target)}{@render row(entry)}{/each}
  {/if}
</nav>
<div class="foot">
  <button class={["row", { active: app.screen === "add" }]} onclick={() => (app.screen = "add")}>Добавить версию или сборку</button>
  <button class="row" onclick={() => (app.screen = "settings")}>Настройки</button>
</div>

<style>
  nav { flex: 1; min-height: 0; overflow-y: auto; padding: 8px 0 16px; }
  h2 { padding: 12px 20px 6px; }
  .row {
    display: flex; align-items: baseline; justify-content: space-between; gap: 12px;
    width: 100%; padding: 8px 20px; text-align: left;
  }
  .row:hover { background: var(--glass); }
  .row:focus-visible { outline-offset: -3px; }
  .active, .active:hover { background: linear-gradient(90deg, var(--tint-strong), transparent); box-shadow: inset 1px 0 var(--accent); }
  .title { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .status { flex: none; font-size: var(--text-s); color: var(--muted); font-variant-numeric: tabular-nums; }
  .active .status { color: inherit; }
  .foot { padding: 8px 0; border-top: 1px solid var(--edge); }
</style>
