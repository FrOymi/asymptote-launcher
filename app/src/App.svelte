<script lang="ts">
  import { onMount, tick } from "svelte";
  import { fade } from "svelte/transition";
  import { setLight, setTheme } from "./design/light";
  import { isStill, setAnimations } from "./design/motion";
  import { Scene } from "./design/scene";
  import { DEFAULT_THEME } from "./design/themes";
  import { app } from "./lib/app.svelte";
  import { errorText, toError } from "./lib/errors";
  import { t } from "./lib/i18n.svelte";
  import AddVersion from "./screens/AddVersion.svelte";
  import Content from "./screens/Content.svelte";
  import Home from "./screens/Home.svelte";
  import Login from "./screens/Login.svelte";
  import SettingsNav from "./screens/SettingsNav.svelte";
  import Packs from "./screens/Packs.svelte";
  import Settings from "./screens/Settings.svelte";
  import Update from "./screens/Update.svelte";
  import Library from "./ui/Library.svelte";
  import ModeSwitch from "./ui/ModeSwitch.svelte";
  import TitleBar from "./ui/TitleBar.svelte";

  let canvas: HTMLCanvasElement;
  let shown = $state(false);
  let failure = $state<string | null>(null);

  onMount(() => {
    setTheme(DEFAULT_THEME);
    setLight(0, true);
    const scene = new Scene(canvas);
    app.scene = scene;
    void (async () => {
      try {
        await app.start();
      } catch (e) {
        failure = errorText(toError(e));
        scene.begin();
        return;
      }
      // Главный экран уже собран, но ещё невидим: по нему сцена узнаёт, где в конце встанут линии.
      await tick();
      setAnimations(app.settings.animations);
      if (app.settings.introAnimation && !isStill()) await scene.playIntro();
      else scene.begin();
      shown = true;
    })();
    return () => scene.destroy();
  });

  // Сцена показывает загрузку того, что выбрано (или починку лаунчера).
  const job = $derived(app.jobs.update ?? (app.screen === "settings" ? app.jobs.launcher : app.current && app.jobs[app.current.target]));
  // Игра запущена, но окна ещё нет: линии сошлись, полёт к звезде продолжается.
  const starting = $derived(app.screen !== "settings" && !!app.current && app.current.target in app.starting);
  $effect(() => app.scene?.setProgress(starting ? 1 : job ? job.progress : null));
  $effect(() => app.scene?.setLinesVisible(app.screen === "home"));
  // Пока идёт игра, видеокарта нужна ей: фон замирает, и только по линиям тихо течёт свет.
  const playing = $derived(app.screen === "home" && !!app.current && app.current.target in app.running && !starting);
  $effect(() => app.scene?.setLinked(playing));
  $effect(() => app.scene?.setPaused(Object.keys(app.running).some((target) => !(target in app.starting))));
</script>

<svelte:window
  onkeydown={(e) => e.key === "Escape" && !(e.target as Element).closest("option") /* закрывают выпадающий список */ && !app.loginOpen && !app.updateOpen && app.screen !== "home" && (app.screen = "home")}
  oncontextmenu={(e) => !(e.target as Element).closest("input, .selectable") && e.preventDefault()}
/>

<canvas bind:this={canvas} aria-hidden="true"></canvas>

{#if failure}
  <div class="failure">
    <TitleBar />
    <h1>{t().notStarted}</h1>
    <p>{failure}</p>
  </div>
{:else if app.ready}
  <div class={["window", { shown }]} inert={!shown}>
    <TitleBar />
    <aside>
      {#if app.screen === "settings"}<SettingsNav />{:else}<Library />{/if}
      <ModeSwitch />
    </aside>
    <main>
      {#if app.screen === "home"}<Home />{:else if app.screen === "content"}<Content />{:else if app.screen === "add"}{#if app.addTab === "packs"}<Packs />{:else}<AddVersion />{/if}{:else}<Settings />{/if}
    </main>
  </div>
  {#if shown && app.loginOpen}<Login />{:else if shown && app.updateOpen && app.update}<Update version={app.update} />{/if}
  {#if app.content.dropping && app.current}<div class="drop"><p>{t().content.drop(app.current.title)}</p></div>{/if}
  {#if app.toast}
    <div class={["toast", { error: app.toast.error }]} role="status" transition:fade={{ duration: isStill() ? 0 : 140 }}>
      <p class="selectable">{app.toast.text}</p>
      <button class="link" onclick={() => (app.toast = null)}>{t().close}</button>
    </div>
  {/if}
{/if}
{#if !shown && !failure}
  <!-- Щелчок пропускает заставку -->
  <button class="skip" aria-label={t().skipIntro} onclick={() => app.scene?.skipIntro()}></button>
{/if}

<style>
  canvas { position: fixed; inset: 0; width: 100%; height: 100%; }
  .window {
    position: relative; height: 100%; opacity: 0; transition: opacity 0.6s ease-out;
    display: grid; grid-template: var(--bar) minmax(0, 1fr) / var(--side) minmax(0, 1fr);
  }
  .window.shown { opacity: 1; }
  .window > :global(header) { grid-column: 1 / -1; }
  aside { display: flex; flex-direction: column; min-height: 0;
    border-right: 1px solid var(--edge); /* без размытия: на такой площади оно заметно нагружает слабые видеокарты */
    background: color-mix(in srgb, var(--bg) 64%, transparent);
  }
  main { position: relative; min-width: 0; min-height: 0; }
  .skip { position: fixed; inset: 0; outline: none; cursor: default; }
  .failure { position: relative; display: grid; gap: 16px; }
  .failure h1, .failure p { padding: 0 var(--pad); max-width: 640px; }
  .drop {
    position: fixed; inset: 12px; z-index: 20; display: grid; place-items: center; padding: 32px; text-align: center; pointer-events: none;
    background: color-mix(in srgb, var(--bg) 92%, transparent); border: 1px dashed var(--accent); border-radius: var(--radius);
  }
  .drop p { font: 420 var(--text-xl) / 1.05 var(--font-display); overflow-wrap: anywhere; }
  .toast {
    position: fixed; right: 24px; bottom: 24px; z-index: 30; max-width: 420px;
    display: flex; align-items: baseline; gap: 20px; padding: 14px 18px;
    background: color-mix(in srgb, var(--bg) 60%, transparent); backdrop-filter: var(--blur); -webkit-backdrop-filter: var(--blur);
    border: 1px solid var(--edge); border-radius: var(--radius); box-shadow: var(--shine);
  }
  .toast.error { border-color: var(--danger); }
</style>
