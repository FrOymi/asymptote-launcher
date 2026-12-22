<!-- Ползунок памяти. null — «сколько советует лаунчер». -->
<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { gigabytes } from "../lib/format";
  let { value = $bindable(), fallback, label, onchange }: { value: number | null; fallback: number; label: string; onchange?: () => void } = $props();

  const STEP = 512;
  // Системе нужно оставить хотя бы 1 ГБ
  const max = Math.max(2048, Math.floor((app.info.totalMemoryMb - 1024) / STEP) * STEP);
  const shown = $derived(Math.min(value ?? fallback, max));
  const set = (next: number | null) => ((value = next), onchange?.());
</script>

<div>
  <p class="line"><strong>{gigabytes(shown)}</strong>
    {#if value === null}<span class="muted">{label}</span>{:else}<button class="link" onclick={() => set(null)}>Вернуть {gigabytes(fallback)} ({label})</button>{/if}
  </p>
  <input type="range" aria-label="Память" min="1024" {max} step={STEP} value={shown} oninput={(e) => set(+e.currentTarget.value)} />
  <p class="ends small muted"><span>1 ГБ</span><span>{gigabytes(max)} из {gigabytes(app.info.totalMemoryMb)}</span></p>
  {#if shown > app.info.totalMemoryMb * 0.75}<p class="small danger">Системе останется мало памяти, компьютер может тормозить.</p>{/if}
</div>

<style>
  .line { display: flex; align-items: baseline; gap: 14px; }
  strong { font: 480 34px / 1 var(--font-display); }
  .ends { display: flex; justify-content: space-between; }
</style>
