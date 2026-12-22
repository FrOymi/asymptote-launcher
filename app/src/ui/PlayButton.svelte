<!-- Кнопка «Играть»: цветное стекло. Линии фона приходят к её середине по высоте. -->
<script lang="ts">
  let { label, disabled = false, onclick, element = $bindable() }: {
    label: string; disabled?: boolean; onclick: () => void; element?: HTMLElement;
  } = $props();
</script>

<button bind:this={element} {disabled} {onclick}>{label}</button>

<style>
  button {
    align-self: flex-start; min-width: 264px; height: 76px; padding: 0 32px;
    background: linear-gradient(color-mix(in srgb, var(--accent) 48%, transparent), color-mix(in srgb, var(--accent) 30%, transparent));
    backdrop-filter: var(--blur); -webkit-backdrop-filter: var(--blur);
    border: 1px solid color-mix(in srgb, var(--accent) 75%, transparent); border-radius: 6px;
    box-shadow: inset 0 1px color-mix(in srgb, var(--ink) 40%, transparent), 0 8px 32px color-mix(in srgb, var(--accent) 14%, transparent);
    font: 560 44px / 1 var(--font-display); font-variant-numeric: tabular-nums; text-shadow: none;
    transition: background-color 0.2s, box-shadow 0.2s;
  }
  button:hover:not(:disabled) {
    background-color: color-mix(in srgb, var(--accent) 34%, transparent);
    box-shadow: inset 0 1px color-mix(in srgb, var(--ink) 55%, transparent), 0 8px 40px color-mix(in srgb, var(--accent) 34%, transparent);
  }
  button:active:not(:disabled) { translate: 0 1px; }
  button:disabled { opacity: 1; background: color-mix(in srgb, var(--accent) 20%, transparent); }
</style>
