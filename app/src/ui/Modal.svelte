<script lang="ts">
  import { onMount, type Snippet } from "svelte";
  let { title, onclose, children }: { title: string; onclose: () => void; children: Snippet } = $props();
  let dialog: HTMLDialogElement;
  onMount(() => dialog.showModal());
</script>

<dialog bind:this={dialog} aria-label={title} oncancel={(e) => (e.preventDefault(), onclose())} onmousedown={(e) => e.target === dialog && onclose()}>
  <div class="body">
    <h1>{title}</h1>
    {@render children()}
  </div>
</dialog>

<style>
  dialog { width: 500px; max-width: 90vw; padding: 0; border: 0; border-radius: var(--radius); background: var(--bg); box-shadow: var(--shine); color: var(--ink); }
  dialog:focus-visible { outline: none; }
  dialog::backdrop { background: color-mix(in srgb, var(--bg) 55%, transparent); }
  .body { display: grid; gap: 18px; padding: 28px 32px 32px; border: 1px solid var(--edge); border-radius: var(--radius); }
  .body :global(.actions) { display: flex; flex-wrap: wrap; gap: 12px; margin-top: 6px; }
</style>
