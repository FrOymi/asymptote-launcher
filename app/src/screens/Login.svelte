<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { api } from "../lib/api";
  import { app } from "../lib/app.svelte";
  import { errorText, toError } from "../lib/errors";
  import { t } from "../lib/i18n.svelte";
  import type { AppError, DeviceCode, Profile } from "../lib/types";
  import Modal from "../ui/Modal.svelte";

  // Обычный путь — окно Microsoft. Запасной — короткий код: его можно ввести и с телефона.
  let step = $state<"ask" | "window" | "code">("ask");
  let code = $state<DeviceCode | null>(null);
  let error = $state<AppError | null>(null);
  let opened = $state(false);
  let attempt = 0;

  async function run(next: "window" | "code", work: (isCurrent: () => boolean) => Promise<{ profile: Profile; remembered: boolean } | null>) {
    const mine = ++attempt;
    const isCurrent = () => mine === attempt;
    [step, code, error, opened] = [next, null, null, false];
    try {
      const result = await work(isCurrent);
      if (result && isCurrent()) await app.loggedIn(result.profile, result.remembered);
    } catch (e) {
      if (!isCurrent()) return;
      const problem = toError(e);
      if (problem.kind === "cancelled") app.closeLogin(); // окно Microsoft закрыли
      else error = problem;
    }
  }

  const withWindow = () => run("window", () => api.loginWindow());

  // Ждать подтверждения начинаем сразу, не дожидаясь нажатия кнопки.
  const withCode = () =>
    run("code", async (isCurrent) => {
      const next = await api.loginStart();
      if (!isCurrent()) return null;
      code = next;
      return api.loginWait();
    });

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
    if (!app.info.microsoftReady) error = { kind: "auth_not_configured", message: "" };
    else if (!app.loginExpired) void withWindow();
  });
  onDestroy(() => {
    attempt++;
    void api.loginCancel();
  });
</script>

<Modal title={t().login.title} onclose={() => app.closeLogin()}>
  {#if error}
    <p>{errorText(error)}</p>
    {#if error.kind === "auth_not_configured"}<p class="muted">{t().login.forAuthor}</p>{/if}
    <div class="actions">
      {#if error.kind !== "auth_not_configured"}<button class="btn solid" onclick={step === "code" ? withCode : withWindow}>{t().retry}</button>{/if}
      <button class="btn" onclick={() => app.closeLogin()}>{t().close}</button>
    </div>
  {:else if step === "ask"}
    <p>{t().login.again}</p>
    <div class="actions">
      <button class="btn solid" onclick={withWindow}>{t().login.signIn}</button>
      <button class="btn" onclick={() => app.closeLogin()}>{t().login.later}</button>
    </div>
  {:else if step === "window"}
    <p>{t().login.window}</p>
    <div class="actions">
      <button class="btn" onclick={() => app.closeLogin()}>{t().cancel}</button>
      <button class="link" onclick={withCode}>{t().login.useCode}</button>
    </div>
  {:else if code}
    <p>{t().login.enterCode}</p>
    <p class="code selectable">{code.userCode}</p>
    {#if opened}<p class="muted">{t().login.copied}</p>{/if}
    <div class="actions">
      <button class="btn solid" onclick={open}>{opened ? t().login.openAgain : t().login.copyAndOpen}</button>
      <button class="btn" onclick={() => app.closeLogin()}>{t().cancel}</button>
    </div>
  {:else}
    <p class="muted">{t().login.gettingCode}</p>
  {/if}
</Modal>

<style>
  .code { font: 440 80px / 0.9 var(--font-display); }
</style>
