<!-- Каталог: слева версии с фильтром, справа — как поставить выбранную. -->
<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { formatDate } from "../lib/format";
  import { t } from "../lib/i18n.svelte";
  import { LOADERS, loaderName } from "../lib/loaders";
  import type { Filter, LoaderChoice, LoaderKind, VersionKind } from "../lib/types";
  import Check from "../ui/Check.svelte";

  const FILTERS: { key: keyof Filter; kind: VersionKind }[] = [
    { key: "release", kind: "release" },
    { key: "snapshot", kind: "snapshot" },
    { key: "oldBeta", kind: "old_beta" },
    { key: "oldAlpha", kind: "old_alpha" },
  ];
  const ROW = 38;

  let query = $state("");
  let chosen = $state<string | null>(null);
  let name = $state("");
  let scroll = $state(0);
  let height = $state(400);
  let list = $state<HTMLElement>();

  const found = $derived.by(() => {
    const kinds = new Set(FILTERS.filter((f) => app.settings.filter[f.key]).map((f) => f.kind));
    const text = query.trim().toLowerCase();
    return (app.manifest?.versions ?? []).filter((v) => kinds.has(v.type) && v.id.toLowerCase().includes(text));
  });
  /** Точное совпадение, спрятанное фильтром: подсказываем, где оно. */
  const hidden = $derived(
    found.length ? null : app.manifest?.versions.find((v) => query.trim() && v.id.toLowerCase().includes(query.trim().toLowerCase())),
  );
  // Версий больше восьмисот: рисуем только видимые строки.
  const first = $derived(Math.max(0, Math.floor(scroll / ROW) - 4));
  const visible = $derived(found.slice(first, first + Math.ceil(height / ROW) + 9));
  const version = $derived(app.manifest?.versions.find((v) => v.id === chosen) ?? null);
  const installed = $derived(!!chosen && app.installed.includes(chosen));

  // Загрузчики модов. Выбранный вид остаётся и при переходе к другой версии игры, если он для неё есть.
  let choices = $state.raw<LoaderChoice[] | null>(null);
  let kind = $state<LoaderKind | "">("");
  let picked = $state("");
  const choice = $derived(choices?.find((c) => c.kind === kind && c.versions.length) ?? null);
  const loader = $derived(
    choice && { kind: choice.kind, version: choice.versions.includes(picked) ? picked : (choice.recommended ?? choice.versions[0]) },
  );
  const defaultName = $derived(loader && `${LOADERS[loader.kind]} ${chosen}`);

  $effect(() => {
    const id = chosen;
    choices = null;
    if (!id) return;
    // Стрелками пролистывают десятки версий: спрашиваем, только когда остановились.
    const timer = setTimeout(async () => {
      const found = await app.loaderChoices(id).catch(() => []);
      if (id === chosen) choices = found;
    }, 200);
    return () => clearTimeout(timer);
  });

  function add() {
    // Пока список загрузчиков не пришёл, выбранный раньше вид нельзя молча отбросить.
    if (chosen && !(kind && !choices)) void app.add(chosen, name.trim() || (defaultName ?? ""), loader);
  }

  function reset() {
    if (list) list.scrollTop = 0;
  }
  function move(step: number) {
    const at = found.findIndex((v) => v.id === chosen);
    const next = Math.min(found.length - 1, Math.max(0, at + step));
    if (!found[next]) return;
    chosen = found[next].id;
    if (!list) return;
    const top = next * ROW;
    if (top < list.scrollTop) list.scrollTop = top;
    if (top + ROW > list.scrollTop + height) list.scrollTop = top + ROW - height;
  }
  function onkeydown(e: KeyboardEvent) {
    if (e.key === "ArrowDown") move(1);
    else if (e.key === "ArrowUp") move(-1);
    else return;
    e.preventDefault();
  }
</script>

<section>
  <div class="head">
    <h1>{t().add.title}</h1>
    <!-- svelte-ignore a11y_autofocus -->
    <input class="input" type="search" placeholder={t().add.search} bind:value={query} oninput={reset} {onkeydown} autofocus aria-label={t().add.searchLabel} />
    <div class="filters">
      {#each FILTERS as f (f.key)}
        <Check bind:checked={app.settings.filter[f.key]} onchange={() => (reset(), app.save())}>{t().add.filters[f.kind]}</Check>
      {/each}
    </div>
  </div>

  <div class="list" bind:this={list} bind:clientHeight={height} onscroll={() => (scroll = list!.scrollTop)} {onkeydown} role="listbox" tabindex="0" aria-label={t().add.list}>
    {#if found.length}
      <div style:height="{found.length * ROW}px" style:padding-top="{first * ROW}px">
        {#each visible as v (v.id)}
          <button class={["row", { active: chosen === v.id }]} role="option" aria-selected={chosen === v.id} tabindex="-1" style:height="{ROW}px" onclick={() => (chosen = v.id)}>
            <span class="id">{v.id}</span>
            <span class={["muted small", { have: app.installed.includes(v.id) }]}>{app.installed.includes(v.id) ? t().add.installed : v.type === "release" ? "" : t().kinds[v.type].toLowerCase()}</span>
            <span class="muted date">{v.releaseTime ? formatDate(v.releaseTime) : ""}</span>
          </button>
        {/each}
      </div>
    {:else if !app.manifest}
      <p class="note">{app.manifestFailed ? t().add.failed : t().add.loading}</p>
      {#if app.manifestFailed}<button class="btn" onclick={() => app.refreshManifest()}>{t().retry}</button>{/if}
    {:else if hidden}
      <p class="note">{t().add.hidden(hidden.id, t().add.filters[hidden.type])}</p>
    {:else}
      <p class="note">{query ? t().add.notFound : t().add.chooseKinds}</p>
    {/if}
  </div>

  <form onsubmit={(e) => (e.preventDefault(), add())}>
    {#if version}
      <h1 class="chosen">{version.id}</h1>
      <label class="muted" for="loader">{t().add.loader}</label>
      <select id="loader" class="input" value={choices ? (choice?.kind ?? "") : kind} onchange={(e) => ((kind = e.currentTarget.value as LoaderKind | ""), (picked = ""))}>
        <option value="">{t().add.noLoader}</option>
        {#each choices ?? [] as c (c.kind)}
          <option value={c.kind} disabled={!c.versions.length}>{c.versions.length ? LOADERS[c.kind] : t().add.silent(LOADERS[c.kind])}</option>
        {/each}
        {#if !choices}
          {#if kind}<option value={kind}>{LOADERS[kind]}</option>{/if}
          <option disabled value="-">{t().add.searching}</option>
        {/if}
      </select>
      {#if choice && loader}
        <label class="muted" for="loader-version">{t().add.loaderVersion(LOADERS[choice.kind])}</label>
        <select id="loader-version" class="input" value={loader.version} onchange={(e) => (picked = e.currentTarget.value)}>
          {#each choice.versions as v (v)}
            <option value={v}>{loaderName(v, version.id)}{v === choice.recommended ? `, ${t().add.advised}` : ""}</option>
          {/each}
        </select>
      {/if}
      <label class="muted" for="name">{t().add.buildName}</label>
      <input id="name" class="input" bind:value={name} maxlength="40" placeholder={defaultName ?? t().add.optional} autocomplete="off" />
      <button class="btn solid" disabled={!!kind && !choices}>{name.trim() || loader ? t().add.create : installed ? t().add.go : t().add.download}</button>
    {:else}
      <p class="muted">{t().add.choose}</p>
    {/if}
  </form>
</section>

<style>
  section {
    height: 100%; padding: 12px 0 0 var(--pad);
    display: grid; grid-template: auto minmax(0, 1fr) / minmax(0, 1fr) 292px; column-gap: 0;
  }
  .head { grid-column: 1 / -1; display: grid; grid-template-columns: 1fr 260px; gap: 18px 24px; align-items: center; padding: 0 32px 18px 0; }
  .filters { grid-column: 1 / -1; display: flex; gap: 26px; }
  .list { overflow-y: auto; border-top: 1px solid var(--edge); margin-left: -16px; }
  .list:focus-visible { outline-offset: -2px; }
  .row { display: grid; grid-template-columns: 1fr auto 150px; gap: 16px; align-items: center; width: 100%; padding: 0 16px; text-align: left; }
  .row:hover { background: var(--glass); }
  .active, .active:hover { background: linear-gradient(90deg, var(--tint-strong), var(--glass)); box-shadow: inset 1px 0 var(--accent); }
  .active .muted { color: inherit; }
  .active .id { font-weight: 600; }
  .have { color: var(--label); }
  .id { font-weight: 500; }
  .date { text-align: right; font-size: var(--text-s); }
  .note { padding: 24px 16px 16px; max-width: 420px; }
  .list .btn { margin-left: 16px; }
  form { padding: 24px 32px; border-top: 1px solid var(--edge); border-left: 1px solid var(--edge); display: flex; flex-direction: column; gap: 10px; overflow-y: auto; }
  form > * { flex: none; }
  form .input + label { margin-top: 6px; }
  .chosen { font-size: 72px; overflow-wrap: anywhere; margin-bottom: 14px; }
  form .btn { margin-top: 10px; }
</style>
