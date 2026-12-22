<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { SECTIONS } from "./sections";
</script>

<nav aria-label="Разделы настроек">
  <button class="row back" onclick={() => (app.screen = "home")}>
    <svg class="icon" viewBox="0 0 16 16" aria-hidden="true"><path d="M7 3L2.5 8L7 13M2.5 8h11" /></svg>Назад к версиям
  </button>
  <h2>Настройки</h2>
  {#each SECTIONS as s (s.id)}
    <button class="row" onclick={() => document.getElementById(s.id)?.scrollIntoView({ behavior: "smooth" })}>{s.name}</button>
  {/each}
</nav>

<style>
  nav { flex: 1; padding-top: 8px; }
  h2 { padding: 0 20px 8px; }
  .row { display: block; width: 100%; padding: 8px 20px; text-align: left; }
  .row:hover { background: var(--glass); }
  .row:focus-visible { outline-offset: -3px; }
  .back { display: flex; align-items: center; gap: 12px; margin-bottom: 20px; }
</style>
