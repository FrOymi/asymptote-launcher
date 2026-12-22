<script lang="ts">
  import { app, type Entry } from "../lib/app.svelte";
  import { t } from "../lib/i18n.svelte";
  import Check from "../ui/Check.svelte";
  import Modal from "../ui/Modal.svelte";
  let { entry, onclose }: { entry: Entry; onclose: () => void } = $props();
  let withWorlds = $state(false);
  const usedBy = $derived(app.builds.filter((b) => !entry.build && b.versionId === entry.versionId));
</script>

<Modal title={entry.build ? t().removal.build : t().removal.version(entry.title)} {onclose}>
  {#if entry.build}
    <p>{t().removal.buildNote(entry.title)}</p>
  {:else}
    {#if usedBy.length}
      <p>{t().removal.usedBy(usedBy.map((b) => b.name).join(", "))}</p>
    {/if}
    <Check bind:checked={withWorlds}>{t().removal.worlds}</Check>
  {/if}
  <div class="actions">
    <button class="btn warn" onclick={() => (void app.remove(entry, withWorlds), onclose())}>{t().remove}</button>
    <button class="btn" onclick={onclose}>{t().removal.keep}</button>
  </div>
</Modal>
