<script lang="ts">
  import { app, type Entry } from "../lib/app.svelte";
  import Check from "../ui/Check.svelte";
  import Modal from "../ui/Modal.svelte";
  let { entry, onclose }: { entry: Entry; onclose: () => void } = $props();
  let withWorlds = $state(false);
  const usedBy = $derived(app.builds.filter((b) => !entry.build && b.versionId === entry.versionId));
</script>

<Modal title={entry.build ? "Удалить сборку?" : "Удалить версию?"} {onclose}>
  {#if entry.build}
    <p>Папка «{entry.title}» вместе с мирами, модами и настройками переместится в корзину. Оттуда её можно вернуть.</p>
  {:else}
    <p>Файлы {entry.title} удалятся с диска. Миры и настройки останутся, а версию можно скачать снова.</p>
    {#if usedBy.length}
      <p>На ней работают сборки: {usedBy.map((b) => b.name).join(", ")}. При следующем запуске они скачают её заново.</p>
    {/if}
    {#if app.settings.separateFolders}
      <Check bind:checked={withWorlds}>Переместить в корзину и миры этой версии</Check>
    {/if}
  {/if}
  <div class="actions">
    <button class="btn warn" onclick={() => (void app.remove(entry, withWorlds), onclose())}>Удалить</button>
    <button class="btn" onclick={onclose}>Оставить</button>
  </div>
</Modal>
