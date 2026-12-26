<!-- Предложение обновить лаунчер: само при запуске или по кнопке из настроек. -->
<script lang="ts">
  import { app, UPDATE_JOB } from "../lib/app.svelte";
  import { t } from "../lib/i18n.svelte";
  import Check from "../ui/Check.svelte";
  import Modal from "../ui/Modal.svelte";

  let { version }: { version: string } = $props();
  const job = $derived(app.jobs[UPDATE_JOB]);
  const byHand = app.screen === "settings"; // сюда пришли сами, напоминания ни при чём
  let silent = $state(false);
  const close = () => (job ? app.cancel(UPDATE_JOB) : app.declineUpdate(silent));
</script>

<Modal title={t().update.title(version)} onclose={close}>
  {#if job}
    <p role="status">{t().update.loading(Math.floor(job.progress * 100))}</p>
    <div class="actions"><button class="btn" disabled={job.cancelling} onclick={close}>{t().cancel}</button></div>
  {:else}
    <p>{t().update.note}</p>
    {#if !byHand && app.settings.updateReminders}<Check bind:checked={silent}>{t().update.silent}</Check>{/if}
    <div class="actions">
      <button class="btn solid" onclick={() => app.installUpdate()}>{t().update.install}</button>
      <button class="btn" onclick={close}>{t().update.later}</button>
    </div>
  {/if}
</Modal>
