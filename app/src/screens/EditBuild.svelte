<script lang="ts">
  import { untrack } from "svelte";
  import { app } from "../lib/app.svelte";
  import { t } from "../lib/i18n.svelte";
  import type { Build } from "../lib/types";
  import Memory from "../ui/Memory.svelte";
  import Modal from "../ui/Modal.svelte";
  let { build, onclose }: { build: Build; onclose: () => void } = $props();
  let name = $state(untrack(() => build.name));
  let memory = $state(untrack(() => build.maxMemoryMb));
  async function submit(e: SubmitEvent) {
    e.preventDefault();
    if (await app.updateBuild(build.id, name, memory)) onclose();
  }
</script>

<Modal title={t().edit.title} {onclose}>
  <form onsubmit={submit}>
    <label class="muted" for="build-name">{t().edit.name}</label>
    <input id="build-name" class="input" bind:value={name} maxlength="40" />
    <span class="muted">{t().edit.memory}</span>
    <Memory bind:value={memory} fallback={app.settings.maxMemoryMb ?? app.info.recommendedMemoryMb} label={t().edit.asInSettings} />
    <div class="actions">
      <button class="btn solid" disabled={!name.trim()}>{t().edit.save}</button>
      <button type="button" class="btn" onclick={onclose}>{t().edit.keep}</button>
    </div>
  </form>
</Modal>

<style>
  form { display: grid; gap: 8px; }
  span { margin-top: 12px; }
</style>
