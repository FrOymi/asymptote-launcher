<!-- Переключатель режимов: зажигает и гасит звезду. -->
<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { t } from "../lib/i18n.svelte";
  const online = $derived(app.settings.mode === "online");
</script>

<button role="switch" aria-checked={online} aria-label={t().onlineMode} onclick={() => app.switchMode()} class={{ online, warming: app.loginOpen && app.loginGoesOnline }}>
  <span class="name">{t().offline}</span>
  <span class="track"><span class="knob"></span></span>
  <span class="name">{t().online}</span>
</button>

<style>
  button {
    display: flex; align-items: center; justify-content: space-between;
    height: 64px; padding: 0 20px; border-top: 1px solid var(--edge); font-weight: 500;
  }
  button:hover { background: var(--glass); }
  button:focus-visible { outline-offset: -3px; }
  /* Звезда скользит по орбите */
  .track { position: relative; width: 72px; height: 24px; }
  .track::before { content: ""; position: absolute; inset: 12px 0 auto; height: 1px; background: var(--edge); }
  .knob {
    position: absolute; left: 0; top: 5px; width: 14px; height: 14px; border-radius: 50%;
    border: 1px solid var(--muted); background: color-mix(in srgb, var(--accent) 30%, var(--bg));
    transition: translate 0.6s cubic-bezier(0.3, 0, 0.1, 1), box-shadow 0.9s, background-color 0.9s;
  }
  .warming .knob { translate: 29px; background: var(--accent); }
  .online .knob {
    translate: 58px; background: var(--ink); border-color: var(--accent);
    box-shadow: 0 0 10px 1px var(--accent), 0 0 22px 4px color-mix(in srgb, var(--accent) 40%, transparent);
  }
  .name { color: var(--muted); }
  button:not(.online) .name:first-child, .online .name:last-child { color: var(--ink); font-weight: 600; }
</style>
