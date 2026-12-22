<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { api } from "../lib/api";
  import { app } from "../lib/app.svelte";
  import { errorText, toError } from "../lib/errors";
  import type { AppError, DeviceCode } from "../lib/types";
  import Modal from "../ui/Modal.svelte";

  let code = $state<DeviceCode | null>(null);
  let error = $state<AppError | null>(null);
  let opened = $state(false);
  let attempt = 0;

  // Ждать подтверждения начинаем сразу: код можно ввести и с телефона, не нажимая кнопку.
  async function start() {
    const mine = ++attempt;
    [code, error, opened] = [null, null, false];
    try {
      const next = await api.loginStart();
      if (mine !== attempt) return;
      code = next;
      const { profile, remembered } = await api.loginWait();
      if (mine === attempt) app.loggedIn(profile, remembered);
    } catch (e) {
      if (mine === attempt && toError(e).kind !== "cancelled") error = toError(e);
    }
  }

  async function open() {
    try {
      await navigator.clipboard.writeText(code!.userCode);
    } catch {
      // код виден на экране, его можно ввести вручную
    }
    opened = true;
    await app.attempt(() => api.loginOpenPage());
  }

  onMount(() => {
    if (app.info.microsoftReady) void start();
    else error = { kind: "auth_not_configured", message: "" };
  });
  onDestroy(() => {
    attempt++;
    void api.loginCancel();
  });
</script>

<Modal title="Вход в аккаунт" onclose={() => app.closeLogin()}>
  {#if error}
    <p>{errorText(error)}</p>
    {#if error.kind === "auth_not_configured"}<p class="muted">Автору лаунчера: как подключить вход, написано в docs/MICROSOFT.md.</p>{/if}
    <div class="actions">
      {#if error.kind !== "auth_not_configured"}<button class="btn solid" onclick={start}>Попробовать снова</button>{/if}
      <button class="btn" onclick={() => app.closeLogin()}>Закрыть</button>
    </div>
  {:else if code}
    <p>Введите этот код на странице Microsoft. Пароль лаунчер не увидит.</p>
    <p class="code selectable">{code.userCode}</p>
    {#if opened}<p class="muted">Код скопирован, страница открыта в браузере. Когда подтвердите вход, лаунчер продолжит сам.</p>{/if}
    <div class="actions">
      <button class="btn solid" onclick={open}>{opened ? "Открыть ещё раз" : "Скопировать и открыть страницу"}</button>
      <button class="btn" onclick={() => app.closeLogin()}>Отменить</button>
    </div>
  {:else}
    <p class="muted">Получаем код для входа.</p>
  {/if}
</Modal>

<style>
  .code { font: 440 80px / 0.9 var(--font-display); }
</style>
