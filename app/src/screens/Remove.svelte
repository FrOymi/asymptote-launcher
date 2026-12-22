<script lang="ts">
  import { app, type Entry } from "../lib/app.svelte";
  import Check from "../ui/Check.svelte";
  import Modal from "../ui/Modal.svelte";
  let { entry, onclose }: { entry: Entry; onclose: () => void } = $props();
  let withWorlds = $state(false);
  const usedBy = $derived(app.builds.filter((b) => !entry.build && b.versionId === entry.versionId));
</script>

<Modal title={entry.build ? "Удалить сборку?" : `Удалить ${entry.title}?`} {onclose}>
  {#if entry.build}
    <p>«{entry.title}» уйдёт в корзину вместе с мирами и модами.</p>
  {:else}
    {#if usedBy.length}
      <p>На ней работают сборки: {usedBy.map((b) => b.name).join(", ")}.</p>
    {/if}
    <Check bind:checked={withWorlds}>Переместить в корзину и миры этой версии</Check>
  {/if}
  <div class="actions">
    <button class="btn warn" onclick={() => (void app.remove(entry, withWorlds), onclose())}>Удалить</button>
    <button class="btn" onclick={onclose}>Оставить</button>
  </div>
</Modal>
