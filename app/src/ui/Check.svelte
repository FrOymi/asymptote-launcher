<!-- Флажок с подписью и пояснением. -->
<script lang="ts">
  import type { Snippet } from "svelte";
  let { checked = $bindable(), disabled = false, label, onchange, children }: {
    checked: boolean; disabled?: boolean; /** Вместо видимой подписи */ label?: string; onchange?: () => void; children?: Snippet;
  } = $props();
</script>

<label>
  <input type="checkbox" bind:checked {disabled} aria-label={label} {onchange} />
  {#if children}<span>{@render children()}</span>{/if}
</label>

<style>
  label { display: flex; gap: 12px; align-items: flex-start; cursor: pointer; }
  input {
    appearance: none; flex: none; width: 20px; height: 20px; margin: 1px 0 0;
    border: 1px solid var(--muted); border-radius: var(--radius); background: var(--glass); display: grid; place-items: center; cursor: pointer;
  }
  label:hover input { border-color: var(--ink); }
  input:checked { background: var(--tint-strong); border-color: var(--accent); }
  input:checked::after { content: ""; width: 11px; height: 6px; border: solid var(--ink); border-width: 0 0 1.5px 1.5px; rotate: -45deg; translate: 0 -2px; }
</style>
