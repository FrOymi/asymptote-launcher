<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { SECTIONS } from "./sections";
</script>

<nav aria-label="Разделы настроек">
  <button class="row back" onclick={() => (app.screen = "home")}>Назад к версиям</button>
  {#each SECTIONS as s (s.id)}
    <button class="row" onclick={() => document.getElementById(s.id)?.scrollIntoView({ behavior: "smooth" })}>{s.name}</button>
  {/each}
</nav>

<style>
  nav { flex: 1; padding-top: 12px; }
  .row { display: block; width: 100%; padding: 8px 20px; text-align: left; }
  .row:hover { background: var(--glass); }
  .row:focus-visible { outline-offset: -3px; }
  .back { margin-bottom: 12px; font-weight: 600; }
</style>
