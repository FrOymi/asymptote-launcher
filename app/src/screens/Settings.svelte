<script lang="ts">
  import { onDestroy } from "svelte";
  import { app, LAUNCHER_JOB } from "../lib/app.svelte";
  import { currentLanguage, LANGUAGES, t, TEXTS } from "../lib/i18n.svelte";
  import Check from "../ui/Check.svelte";
  import Memory from "../ui/Memory.svelte";
  import Colors from "./Colors.svelte";

  const s = $derived(app.settings);
  const save = () => app.save();
  const repair = $derived(app.jobs[LAUNCHER_JOB]);
  const busy = $derived(app.busy);

  let customSize = $state(!!app.settings.resolution);
  let width = $state(app.settings.resolution?.width ?? 1280);
  let height = $state(app.settings.resolution?.height ?? 720);
  function saveSize() {
    const ok = width >= 320 && height >= 240;
    if (customSize && !ok) return; // недописанное число не сохраняем
    app.settings.resolution = customSize ? { width, height } : null;
    save();
  }

  // Уходя из настроек, возвращаем свет текущего режима (раздел «Цвета» мог показать другой).
  onDestroy(() => app.previewLight(app.settings.mode));
</script>

<section>
  <div id="game" class="part">
    <h1>{t().settings.game}</h1>

    <div class="field">
      <h2>{t().settings.memory}</h2>
      <Memory bind:value={app.settings.maxMemoryMb} fallback={app.info.recommendedMemoryMb} label={t().settings.advised} onchange={save} />
    </div>

    <div class="field">
      <h2>{t().settings.window}</h2>
      <Check bind:checked={customSize} onchange={saveSize}>{t().settings.customSize}</Check>
      {#if customSize}
        <div class="pair">
          <input class="input" type="number" min="320" aria-label={t().settings.width} bind:value={width} oninput={saveSize} />
          <span>{t().settings.by}</span>
          <input class="input" type="number" min="240" aria-label={t().settings.height} bind:value={height} oninput={saveSize} />
        </div>
      {/if}
      <Check checked={s.afterLaunch === "hide"} onchange={() => ((app.settings.afterLaunch = s.afterLaunch === "hide" ? "keep" : "hide"), save())}>
        {t().settings.hide}
      </Check>
    </div>

    <details class="field">
      <summary>{t().settings.java}</summary>
      <p>{s.javaPath ?? t().settings.javaAuto}</p>
      {#if s.javaPath}<p class="small muted">{t().settings.javaOwn}</p>{/if}
      <div class="pair">
        <button class="btn" onclick={() => app.pickJava()}>{t().settings.javaPick}</button>
        {#if s.javaPath}<button class="link" onclick={() => ((app.settings.javaPath = null), save())}>{t().settings.javaReset}</button>{/if}
      </div>
      <label class="muted" for="jvm">{t().settings.javaArgs}</label>
      <input id="jvm" class="input" bind:value={app.settings.jvmArgs} oninput={save} placeholder="-XX:+UseG1GC" spellcheck="false" autocomplete="off" />
    </details>
  </div>

  <div id="launcher" class="part">
    <h1>{t().settings.launcher}</h1>

    {#if app.update}
      <div class="field">
        <h2>{t().update.title(app.update)}</h2>
        <div><button class="btn solid" disabled={busy} onclick={() => (app.updateOpen = true)}>{t().update.install}</button></div>
      </div>
    {/if}

    <div class="field">
      <h2>{t().settings.language}</h2>
      <div class="choice" role="group" aria-label={t().settings.language}>
        {#each LANGUAGES as id (id)}
          <button class={{ active: currentLanguage() === id }} aria-pressed={currentLanguage() === id} lang={id} onclick={() => app.setLanguage(id)}>{TEXTS[id].name}</button>
        {/each}
      </div>
    </div>

    <div class="field">
      <h2>{t().settings.folder}</h2>
      <p class="selectable path">{app.info.dataDir}</p>
      {#if app.info.nonAsciiPath}
        <p class="danger">{t().settings.nonAscii}</p>
      {/if}
      <div class="pair">
        <button class="btn" disabled={busy} onclick={() => app.changeDataDir(false)}>{t().settings.pickFolder}</button>
        <button class="btn" onclick={() => app.openFolder(null)}>{t().settings.openFolder}</button>
        {#if s.dataDir}<button class="link" disabled={busy} onclick={() => app.changeDataDir(true)}>{t().settings.resetFolder}</button>{/if}
      </div>
      <p class="small muted">{t().settings.folderNote}</p>
    </div>

    <div class="field">
      <h2>{t().settings.repair}</h2>
      <p>{t().settings.repairNote}</p>
      <div class="pair">
        {#if repair}
          <span class="percent">{t().settings.repairing}</span>
          <button class="link" disabled={repair.cancelling} onclick={() => app.cancel(LAUNCHER_JOB)}>{t().cancel}</button>
        {:else}
          <button class="btn" disabled={busy} onclick={() => app.repairLauncher()}>{t().settings.repairButton}</button>
        {/if}
      </div>
    </div>

    <div class="field">
      <h2>{t().settings.animation}</h2>
      <Check bind:checked={app.settings.animations} onchange={() => app.applyAnimations()}>
        {t().settings.animations}
        <span class="note">{t().settings.animationsNote}</span>
      </Check>
      {#if s.animations}<Check bind:checked={app.settings.introAnimation} onchange={save}>{t().settings.intro}</Check>{/if}
    </div>
  </div>

  <div id="colors" class="part">
    <h1>{t().settings.colors}</h1>
    <Colors />
  </div>

  <div id="account" class="part">
    <h1>{t().settings.account}</h1>
    <div class="field">
      {#if app.account}
        <p>{t().settings.signedInAs} <strong>{app.account.name}</strong>.</p>
        <div class="pair">
          <button class="btn" onclick={() => app.openLogin(false)}>{t().settings.otherAccount}</button>
          <button class="btn" onclick={() => app.logout()}>{t().settings.signOut}</button>
        </div>
      {:else}
        <p>{t().settings.accountNote}</p>
        <div><button class="btn" onclick={() => app.openLogin(false)}>{t().settings.signIn}</button></div>
      {/if}
    </div>
  </div>

  <p class="legal small muted">Asymptote {app.info.appVersion}. {t().settings.legal}</p>
</section>

<style>
  section { height: 100%; overflow-y: auto; padding: 12px var(--pad) 48px; }
  .part { max-width: 600px; padding-bottom: 44px; scroll-margin-top: 0; }
  .field { display: grid; gap: 14px; margin-top: 36px; }
  .part + .part { border-top: 1px solid var(--edge); padding-top: 36px; }
  .legal { max-width: 600px; border-top: 1px solid var(--edge); padding-top: 18px; }
  .note { display: block; margin-top: 2px; font-size: var(--text-s); color: var(--muted); }
  .pair { display: flex; align-items: center; gap: 14px; }
  .pair .input { width: 110px; }
  .path { padding: 10px 12px; background: var(--glass); border-radius: var(--radius); overflow-wrap: anywhere; }
  summary { cursor: pointer; text-decoration: underline; text-decoration-color: var(--line); text-underline-offset: 5px; }
  details > :not(summary) { margin-top: 14px; }
  details label { display: block; }
</style>
