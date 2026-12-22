<script lang="ts">
  import { untrack } from "svelte";
  import { app } from "../lib/app.svelte";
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

<Modal title="Изменить сборку" {onclose}>
  <form onsubmit={submit}>
    <label class="muted" for="build-name">Название</label>
    <input id="build-name" class="input" bind:value={name} maxlength="40" />
    <span class="muted">Память</span>
    <Memory bind:value={memory} fallback={app.settings.maxMemoryMb ?? app.info.recommendedMemoryMb} label="как в настройках" />
    <div class="actions">
      <button class="btn solid" disabled={!name.trim()}>Сохранить</button>
      <button type="button" class="btn" onclick={onclose}>Не менять</button>
    </div>
  </form>
</Modal>

<style>
  form { display: grid; gap: 8px; }
  span { margin-top: 12px; }
</style>
