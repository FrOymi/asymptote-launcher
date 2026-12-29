<script lang="ts">
  import { app, type Entry, type Job } from "../lib/app.svelte";
  import { contentKinds } from "../lib/content.svelte";
  import { isValidNick, lastPlayedText, megabytes } from "../lib/format";
  import { t } from "../lib/i18n.svelte";
  import { LOADERS } from "../lib/loaders";
  import type { Build } from "../lib/types";
  import More from "../ui/More.svelte";
  import PlayButton from "../ui/PlayButton.svelte";
  import EditBuild from "./EditBuild.svelte";
  import Log from "./Log.svelte";
  import Remove from "./Remove.svelte";

  let button = $state<HTMLElement>();
  let nickInput = $state<HTMLInputElement>();
  let nickTouched = $state(false);
  let dialog = $state<"edit" | "remove" | "log" | null>(null);

  const entry = $derived(app.current);
  const job = $derived(entry ? app.jobs[entry.target] : undefined);
  const running = $derived(!!entry && app.running[entry.target] !== undefined);
  const starting = $derived(!!entry && entry.target in app.starting);
  const crashed = $derived(!!entry && entry.target in app.crashed);
  const online = $derived(app.settings.mode === "online");
  const nickOk = $derived(isValidNick(app.settings.nick));

  // Название занимает всю ширину колонки: чем оно короче, тем крупнее. Очень длинные переносятся на вторую строку.
  const [TITLE_WIDTH, BIGGEST, SMALLEST] = [370, 176, 60];
  const ruler = document.createElement("canvas").getContext("2d")!;
  let fontsReady = $state(false);
  void document.fonts.load('420 100px "Sofia Sans Extra Condensed Variable"', "аa1").then(() => (fontsReady = true));
  const size = $derived.by(() => {
    void fontsReady;
    ruler.font = '420 100px "Sofia Sans Extra Condensed Variable"';
    const width = ruler.measureText(entry?.title ?? "").width;
    return Math.round(Math.min(BIGGEST, Math.max(SMALLEST, (TITLE_WIDTH / width) * 98)));
  });

  const buildText = ({ versionId, loader }: Build) =>
    loader ? t().home.buildWith(versionId, LOADERS[loader.kind]) : t().home.buildOn(versionId);

  function details(entry: Entry): string {
    const parts = [entry.build ? buildText(entry.build) : entry.kind ? t().kinds[entry.kind] : t().home.version];
    const played = lastPlayedText(app.settings.lastPlayed[entry.target]);
    parts.push(!entry.installed ? t().home.willDownload : (played ?? t().home.neverPlayed));
    return parts.join(", ");
  }

  function jobText(job: Job): string {
    if (job.cancelling) return t().home.stopping;
    // Игра ждёт, пока докачаются выбранные моды.
    if (job.kind === "play" && !job.totalBytes && Object.keys(app.jobs).some((key) => key.startsWith(`${entry?.target}/`))) return t().home.waiting;
    if (job.kind === "play" && entry?.installed && !job.totalBytes) return t().home.stages.done;
    if (!job.started && Object.keys(app.jobs).filter((key) => !key.includes("/")).length > 1) return t().home.waiting;
    let text = job.kind === "repair" ? t().home.checking(t().home.stages[job.stage].toLowerCase()) : t().home.stages[job.stage];
    if (job.totalBytes) text += `, ${megabytes(Math.min(job.doneBytes, job.totalBytes))} ${t().of} ${megabytes(job.totalBytes)}`;
    if (job.totalBytes && job.speed > 50_000) text += `, ${megabytes(job.speed)}${t().perSecond}`;
    return text;
  }

  function play() {
    if (!entry) return;
    if (!online && !nickOk) {
      nickTouched = true;
      nickInput?.focus();
      return;
    }
    void app.play(entry);
  }

  /** Под «Играть» остаётся только частое, остальное — в меню. */
  const actions = $derived.by(() => {
    if (!entry) return [];
    const texts = t().home;
    const list: { label: string; run: () => void }[] = [{ label: texts.folder, run: () => void app.openFolder(entry.target) }];
    if (app.logs[entry.target]?.length) list.push({ label: texts.log, run: () => (dialog = "log") });
    if (entry.build) list.push({ label: texts.edit, run: () => (dialog = "edit") });
    if (entry.installed && !running) list.push({ label: texts.repair, run: () => void app.repair(entry) });
    if ((entry.installed || entry.build) && !running) list.push({ label: t().remove, run: () => (dialog = "remove") });
    return list;
  });

  // Линии фона приходят точно к середине кнопки «Играть».
  $effect(() => {
    if (!button) return;
    const place = () => {
      const box = button!.getBoundingClientRect();
      if (box.width) app.scene?.place(box.left + 372, box.top + box.height / 2);
    };
    const observer = new ResizeObserver(place);
    observer.observe(button);
    observer.observe(document.body);
    place();
    return () => observer.disconnect();
  });
</script>

{#if entry}
  <section>
    <div class="top">
      <h1 style:font-size="{size}px" title={entry.title}>{entry.title}</h1>
      <p class="muted">{details(entry)}</p>
    </div>

    <div class="player">
      {#if online}
        <span class="muted">{t().home.playAs}</span><strong>{app.account?.name}</strong>
      {:else}
        <label class="muted" for="nick">{t().home.playAs}</label>
        <input
          id="nick" bind:this={nickInput} bind:value={app.settings.nick} placeholder={t().home.nick} maxlength="16"
          autocomplete="off" spellcheck="false" aria-invalid={nickTouched && !nickOk}
          oninput={() => app.save()} onblur={() => (nickTouched = app.settings.nick !== "")}
          onkeydown={(e) => e.key === "Enter" && !job && !running && play()}
        />
        {#if nickTouched && !nickOk}<p class="danger small">{t().home.nickRule}</p>{/if}
      {/if}
    </div>

    {#if running}
      <PlayButton bind:element={button} label={starting ? t().home.starting : t().home.inGame} disabled onclick={() => {}} />
    {:else if job}
      <PlayButton bind:element={button} label={jobText(job) === t().home.stages.done ? t().home.starting : `${Math.floor(job.progress * 100)}%`} disabled onclick={() => {}} />
    {:else}
      <PlayButton bind:element={button} label={t().home.play} onclick={play} />
    {/if}

    <div class="below" aria-live="polite">
      {#if job}
        <p class="status">{jobText(job)}</p>
        <div class="actions"><button class="link" disabled={job.cancelling} onclick={() => app.cancel(entry.target)}>{t().cancel}</button></div>
      {:else}
        <div class="actions">
          <!-- Не на месте «Играть»: случайный второй щелчок не должен закрывать игру -->
          {#if running}<button class="link" onclick={() => app.stop(entry.target)}>{t().home.closeGame}</button>{/if}
          <button class="link" onclick={() => app.content.open(entry)}>{t().content.kinds[contentKinds(entry)[0]]}</button>
          {#key entry.target}<More {actions} />{/key}
        </div>
        <!-- Под действиями, а не над ними: иначе строка сдвигалась бы при переходе к упавшей версии -->
        {#if crashed}<p class="crash danger">{t().home.crashed} <button class="link" onclick={() => (dialog = "log")}>{t().home.openLog}</button></p>{/if}
      {/if}
    </div>
  </section>

  {#if dialog === "edit" && entry.build}<EditBuild build={entry.build} onclose={() => (dialog = null)} />{/if}
  {#if dialog === "remove"}<Remove {entry} onclose={() => (dialog = null)} />{/if}
  {#if dialog === "log"}<Log {entry} onclose={() => (dialog = null)} />{/if}
{:else}
  <section class="empty">
    <h1>{t().home.noList}</h1>
    {#if app.manifestFailed}
      <p>{t().home.needInternet}</p>
      <button class="btn solid" onclick={() => app.refreshManifest()}>{t().retry}</button>
    {:else}
      <p class="muted">{t().home.loadingList}</p>
    {/if}
  </section>
{/if}

<style>
  /* Кнопка «Играть» стоит на одном месте при любом названии и состоянии: её положение зависит только от высоты окна.
     Название прижато к ней снизу и растёт вверх, у строки ника и блока под кнопкой высота постоянная. */
  section {
    height: 100%; padding: 0 var(--pad); display: flex; flex-direction: column;
    text-shadow: 0 0 3px var(--bg), 0 0 14px var(--bg); /* отделяет текст от неба, холмов и пролетающих звёзд */
  }
  .top { flex: 1; min-height: 0; width: 376px; display: flex; flex-direction: column; justify-content: flex-end; }
  h1 { overflow-wrap: anywhere; margin: 0 0 18px -3px; line-height: 0.88; font-weight: 420; }
  .player { position: relative; display: flex; align-items: baseline; gap: 8px; height: 28px; margin: 30px 0 22px; }
  .player strong, .player input { font-size: 18px; }
  .player input {
    width: 190px; padding: 0 0 2px; background: none; border: 0; border-bottom: 1px solid var(--muted);
    font-weight: 600; outline: none;
  }
  .player input:hover, .player input:focus { border-color: var(--accent); box-shadow: 0 1px var(--accent); }
  .player input::placeholder { font-weight: 400; color: var(--muted); }
  .player input[aria-invalid="true"] { border-color: var(--danger); }
  .player p { position: absolute; left: 0; top: 100%; }
  .below { flex: none; height: 33%; padding-top: 22px; }
  .status { margin-bottom: 10px; font-variant-numeric: tabular-nums; }
  .actions { display: flex; gap: 24px; }
  .crash { margin-top: 12px; }
  .empty { gap: 16px; align-items: flex-start; justify-content: center; }
</style>
