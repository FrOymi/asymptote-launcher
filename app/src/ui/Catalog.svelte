<!-- Каркас «Добавить версию»: вкладки, поиск, список слева и выбранное справа. -->
<script lang="ts">
  import type { Snippet } from "svelte";
  import { app } from "../lib/app.svelte";
  import { t } from "../lib/i18n.svelte";

  let { search, filters, children, side, onadd }: { search: Snippet; filters?: Snippet; children: Snippet; side: Snippet; onadd: () => void } = $props();
</script>

<section aria-label={t().add.title}>
  <div class="head">
    <div class="kinds">
      {#each ["versions", "packs"] as const as tab (tab)}
        <button class={{ active: app.addTab === tab }} aria-pressed={app.addTab === tab} onclick={() => (app.addTab = tab)}>{t().add.tabs[tab]}</button>
      {/each}
    </div>
    <div class="search">{@render search()}</div>
    {#if filters}<div class="filters">{@render filters()}</div>{/if}
  </div>
  {@render children()}
  <form onsubmit={(e) => (e.preventDefault(), onadd())}>{@render side()}</form>
</section>

<style>
  section {
    height: 100%; padding: 12px 0 0 var(--pad);
    display: grid; grid-template: auto minmax(0, 1fr) / minmax(0, 1fr) 292px; column-gap: 0;
  }
  .head { grid-column: 1 / -1; display: grid; gap: 18px; padding: 0 32px 18px 0; }
  /* Поле кончается там же, где список под ним, на обеих вкладках */
  .search { display: grid; grid-template-columns: minmax(0, 1fr) 228px; gap: 32px; }
  .kinds { display: flex; gap: clamp(18px, 2.3vw, 26px); }
  .kinds button { white-space: nowrap; font: 420 clamp(36px, 4.2vw, var(--text-xl)) / 48px var(--font-display); color: var(--muted); }
  .kinds button:hover, .kinds .active { color: var(--ink); }
  .filters { display: flex; align-items: center; gap: 26px; }
  form { padding: 24px 32px 16px; border-top: 1px solid var(--edge); border-left: 1px solid var(--edge); display: flex; flex-direction: column; gap: 10px; overflow-y: auto; }
  form > :global(*) { flex: none; }
  form > :global(.input + label) { margin-top: 6px; }
  form > :global(.btn) { margin-top: 10px; }
</style>
