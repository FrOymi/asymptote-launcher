<script lang="ts">
  import { onDestroy } from "svelte";
  import { app, LAUNCHER_JOB } from "../lib/app.svelte";
  import Check from "../ui/Check.svelte";
  import Memory from "../ui/Memory.svelte";
  import Colors from "./Colors.svelte";

  const s = $derived(app.settings);
  const save = () => app.save();
  const repair = $derived(app.jobs[LAUNCHER_JOB]);
  const busy = $derived(Object.keys(app.jobs).length > 0 || Object.keys(app.running).length > 0);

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
    <h1>Игра</h1>

    <div class="field">
      <h2>Память</h2>
      <Memory bind:value={app.settings.maxMemoryMb} fallback={app.info.recommendedMemoryMb} label="советуем" onchange={save} />
    </div>

    <div class="field">
      <h2>Папки версий</h2>
      <Check bind:checked={app.settings.separateFolders} onchange={save}>
        Своя папка для каждой версии
        <span class="note">Миры, моды и настройки версий не смешиваются. Созданные миры не переезжают: общие ждут в общей папке, отдельные в папке своей версии, и увидеть их снова можно, переключив настройку обратно. У сборок своя папка есть всегда.</span>
      </Check>
    </div>

    <div class="field">
      <h2>Окно игры</h2>
      <Check bind:checked={customSize} onchange={saveSize}>Задать размер окна</Check>
      {#if customSize}
        <div class="pair">
          <input class="input" type="number" min="320" aria-label="Ширина" bind:value={width} oninput={saveSize} />
          <span>на</span>
          <input class="input" type="number" min="240" aria-label="Высота" bind:value={height} oninput={saveSize} />
        </div>
      {/if}
      <Check checked={s.afterLaunch === "hide"} onchange={() => ((app.settings.afterLaunch = s.afterLaunch === "hide" ? "keep" : "hide"), save())}>
        Прятать лаунчер, пока игра запущена
      </Check>
    </div>

    <details class="field">
      <summary>Для опытных: Java и её параметры</summary>
      <p>{s.javaPath ?? "Лаунчер сам подбирает и скачивает Java для каждой версии."}</p>
      {#if s.javaPath}<p class="small muted">Эта Java включится для всех версий. Старым нужна Java 8, новым более свежая.</p>{/if}
      <div class="pair">
        <button class="btn" onclick={() => app.pickJava()}>Выбрать свою Java</button>
        {#if s.javaPath}<button class="link" onclick={() => ((app.settings.javaPath = null), save())}>Вернуть автоматический выбор</button>{/if}
      </div>
      <label class="muted" for="jvm">Дополнительные параметры Java</label>
      <input id="jvm" class="input" bind:value={app.settings.jvmArgs} oninput={save} placeholder="-XX:+UseG1GC" spellcheck="false" autocomplete="off" />
    </details>
  </div>

  <div id="launcher" class="part">
    <h1>Лаунчер</h1>

    <div class="field">
      <h2>Папка лаунчера</h2>
      <p class="selectable path">{app.info.dataDir}</p>
      {#if app.info.nonAsciiPath}
        <p class="danger">В пути есть нелатинские буквы. Старые версии игры могут не запуститься, лучше выбрать папку вроде D:\Games\Asymptote.</p>
      {/if}
      <div class="pair">
        <button class="btn" disabled={busy} onclick={() => app.changeDataDir(false)}>Выбрать другую</button>
        <button class="btn" onclick={() => app.openFolder(null)}>Открыть</button>
        {#if s.dataDir}<button class="link" disabled={busy} onclick={() => app.changeDataDir(true)}>Вернуть стандартную</button>{/if}
      </div>
      <p class="small muted">Если в выбранной папке уже есть файлы, лаунчер заведёт в ней свою. Скачанные версии и миры не переезжают: они останутся в прежней папке, и к ней можно вернуться.</p>
    </div>

    <div class="field">
      <h2>Починка</h2>
      <p>Проверит файлы всех установленных версий и Java, скачает испорченное заново и уберёт временные файлы. Миры и сборки не изменятся.</p>
      <div class="pair">
        {#if repair}
          <span class="percent">Проверяем файлы</span>
          <button class="link" disabled={repair.cancelling} onclick={() => app.cancel(LAUNCHER_JOB)}>Отменить</button>
        {:else}
          <button class="btn" disabled={busy} onclick={() => app.repairLauncher()}>Починить лаунчер</button>
        {/if}
      </div>
    </div>

    <div class="field">
      <h2>Анимация</h2>
      <Check bind:checked={app.settings.introAnimation} onchange={save}>Показывать заставку при запуске</Check>
      <Check bind:checked={app.settings.liveBackground} onchange={save}>
        Движение звёзд на фоне
        <span class="note">Выключите, если лаунчер тормозит. Во время игры звёзды замирают сами, только по линиям тихо течёт свет.</span>
      </Check>
    </div>
  </div>

  <div id="colors" class="part">
    <h1>Цвета</h1>
    <Colors />
  </div>

  <div id="account" class="part">
    <h1>Аккаунт</h1>
    <div class="field">
      {#if app.account}
        <p>Вы вошли как <strong>{app.account.name}</strong>. Аккаунт сохраняется и в офлайн-режиме, а при запуске лаунчер сам включает онлайн.</p>
        <div class="pair">
          <button class="btn" onclick={() => app.openLogin(false)}>Войти в другой аккаунт</button>
          <button class="btn" onclick={() => app.logout()}>Выйти</button>
        </div>
      {:else}
        <p>Аккаунт Microsoft нужен для онлайн-режима. В офлайне достаточно ника. После входа отсюда режим не изменится, онлайн включается переключателем внизу слева.</p>
        <div><button class="btn" onclick={() => app.openLogin(false)}>Войти через Microsoft</button></div>
      {/if}
    </div>
    <p class="small muted">Asymptote {app.info.appVersion}. Не является продуктом Mojang или Microsoft.</p>
  </div>
</section>

<style>
  section { height: 100%; overflow-y: auto; padding: 12px var(--pad) 48px; }
  .part { max-width: 600px; padding-bottom: 44px; scroll-margin-top: 0; }
  .field { display: grid; gap: 14px; margin-top: 36px; }
  .part + .part { border-top: 1px solid var(--edge); padding-top: 36px; }
  .note { display: block; margin-top: 2px; font-size: var(--text-s); color: var(--muted); }
  .pair { display: flex; align-items: center; gap: 14px; }
  .pair .input { width: 110px; }
  .path { padding: 10px 12px; background: var(--glass); border-radius: var(--radius); overflow-wrap: anywhere; }
  summary { cursor: pointer; text-decoration: underline; text-decoration-color: var(--line); text-underline-offset: 5px; }
  details > :not(summary) { margin-top: 14px; }
  details label { display: block; }
</style>
