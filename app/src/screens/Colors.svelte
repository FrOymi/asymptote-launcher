<!-- Выбор готовой пары цветов и ручная настройка. -->
<script lang="ts">
  import { contrast, readable } from "../design/color";
  import { opposite, PRESETS, type Palette } from "../design/themes";
  import { app } from "../lib/app.svelte";
  import type { Mode } from "../lib/types";

  const FIELDS: { key: keyof Palette; name: string }[] = [
    { key: "bg", name: "Фон" },
    { key: "ink", name: "Текст" },
    { key: "accent", name: "Кнопки и линии" },
  ];
  const NAMES: Record<Mode, string> = { offline: "Офлайн", online: "Онлайн" };

  let mode = $state<Mode>(app.settings.mode);
  // Переключатель внизу слева мог сменить режим, пока открыт этот экран.
  $effect(() => {
    mode = app.settings.mode;
  });
  const other = $derived<Mode>(mode === "offline" ? "online" : "offline");
  const palette = $derived(app.theme[mode]);
  const unreadable = $derived(contrast(palette.ink, palette.bg) < 4.5);

  function show(next: Mode) {
    mode = next;
    app.previewLight(next);
  }
  const change = (target: Mode, next: Palette) =>
    app.setTheme({ ...$state.snapshot(app.theme), preset: null, [target]: next });
</script>

<div class="field">
  <h2>Готовые пары</h2>
  <div class="presets">
    {#each PRESETS as p (p.id)}
      <button class={{ active: app.theme.preset === p.id }} aria-pressed={app.theme.preset === p.id} onclick={() => app.setTheme({ preset: p.id, offline: p.offline, online: p.online })}>
        <!-- Один шар, освещённый с двух сторон -->
        <svg viewBox="0 0 64 64" aria-hidden="true">
          <defs>
            <linearGradient id="g-{p.id}"><stop offset=".18" stop-color={p.offline.accent} /><stop offset=".42" stop-color={p.offline.bg} /><stop offset=".58" stop-color={p.online.bg} /><stop offset=".9" stop-color={p.online.accent} /></linearGradient>
          </defs>
          <circle cx="32" cy="32" r="26" fill="url(#g-{p.id})" />
        </svg>
        {p.name}
      </button>
    {/each}
  </div>
</div>

<div class="field">
  <h2>Свои цвета</h2>
  <div class="modes" role="group" aria-label="Какой режим настраиваем">
    {#each ["offline", "online"] as const as m (m)}
      <button class={{ active: mode === m }} aria-pressed={mode === m} onclick={() => show(m)}>{NAMES[m]}</button>
    {/each}
  </div>
  <div class="pickers">
    {#each FIELDS as f (f.key)}
      <label>
        <input type="color" value={palette[f.key]} oninput={(e) => change(mode, { ...palette, [f.key]: e.currentTarget.value })} />
        <span>{f.name}<br /><small class="muted">{palette[f.key]}</small></span>
      </label>
    {/each}
  </div>
  {#if unreadable}
    <p class="danger">Текст сливается с фоном. <button class="link" onclick={() => change(mode, { ...palette, ink: readable(palette.ink, palette.bg, 7) })}>Исправить цвет текста</button></p>
  {/if}
  <div>
    <button class="btn" onclick={() => change(other, opposite(palette, other))}>Подобрать противоположный {NAMES[other].toLowerCase()}</button>
  </div>
</div>

<style>
  .field { display: grid; gap: 14px; margin-top: 28px; }
  .presets { display: flex; gap: 12px; }
  .presets button { flex: 1; display: grid; justify-items: center; gap: 10px; padding: 18px 0 14px; border: 1px solid transparent; border-radius: var(--radius); }
  .presets svg { width: 64px; height: 64px; }
  .presets button:hover { background: var(--glass); }
  .presets .active, .presets .active:hover { background: var(--glass-strong); border-color: var(--edge); }
  .modes { display: flex; }
  .modes button { height: 36px; padding: 0 18px; border: 1px solid var(--edge); background: var(--glass); }
  .modes button + button { border-left: 0; }
  .modes .active { background: var(--tint); }
  .pickers { display: flex; gap: 32px; }
  .pickers label { display: flex; gap: 12px; align-items: center; line-height: 1.25; cursor: pointer; }
  input[type="color"] { appearance: none; width: 48px; height: 48px; padding: 0; border: 1px solid var(--muted); background: none; cursor: pointer; }
  input[type="color"]::-webkit-color-swatch-wrapper { padding: 3px; }
  input[type="color"]::-webkit-color-swatch { border: 0; border-radius: 0; }
</style>
