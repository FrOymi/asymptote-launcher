<!-- Каталог: слева версии с фильтром, справа — как поставить выбранную. -->
<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { formatDate, KIND_NAMES } from "../lib/format";
  import type { Filter, VersionKind } from "../lib/types";
  import Check from "../ui/Check.svelte";

  const FILTERS: { key: keyof Filter; label: string; kind: VersionKind }[] = [
    { key: "release", label: "Релизы", kind: "release" },
    { key: "snapshot", label: "Снапшоты", kind: "snapshot" },
    { key: "oldBeta", label: "Бета", kind: "old_beta" },
    { key: "oldAlpha", label: "Альфа", kind: "old_alpha" },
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
    <h1>Добавить версию</h1>
    <!-- svelte-ignore a11y_autofocus -->
    <input class="input" type="search" placeholder="Найти, например 1.20" bind:value={query} oninput={reset} {onkeydown} autofocus aria-label="Поиск версии" />
    <div class="filters">
      {#each FILTERS as f (f.key)}
        <Check bind:checked={app.settings.filter[f.key]} onchange={() => (reset(), app.save())}>{f.label}</Check>
      {/each}
    </div>
  </div>

  <div class="list" bind:this={list} bind:clientHeight={height} onscroll={() => (scroll = list!.scrollTop)} {onkeydown} role="listbox" tabindex="0" aria-label="Версии">
    {#if found.length}
      <div style:height="{found.length * ROW}px" style:padding-top="{first * ROW}px">
        {#each visible as v (v.id)}
          <button class={["row", { active: chosen === v.id }]} role="option" aria-selected={chosen === v.id} tabindex="-1" style:height="{ROW}px" onclick={() => (chosen = v.id)}>
            <span class="id">{v.id}</span>
            <span class={["muted small", { have: app.installed.includes(v.id) }]}>{app.installed.includes(v.id) ? "установлена" : v.type === "release" ? "" : KIND_NAMES[v.type].toLowerCase()}</span>
            <span class="muted date">{v.releaseTime ? formatDate(v.releaseTime) : ""}</span>
          </button>
        {/each}
      </div>
    {:else if !app.manifest}
      <p class="note">{app.manifestFailed ? "Список версий не загрузился. Проверьте интернет." : "Загружаем список версий."}</p>
      {#if app.manifestFailed}<button class="btn" onclick={() => app.refreshManifest()}>Попробовать снова</button>{/if}
    {:else if hidden}
      <p class="note">{hidden.id} есть в списке, но этот вид версий сейчас скрыт. Включите «{FILTERS.find((f) => f.kind === hidden.type)?.label ?? KIND_NAMES[hidden.type]}» выше.</p>
    {:else}
      <p class="note">{query ? "Такой версии нет." : "Отметьте выше, какие версии показывать."}</p>
    {/if}
  </div>

  <form onsubmit={(e) => (e.preventDefault(), chosen && void app.add(chosen, name))}>
    {#if version}
      <h1 class="chosen">{version.id}</h1>
      <label class="muted" for="name">Название сборки, если нужна отдельная</label>
      <input id="name" class="input" bind:value={name} maxlength="40" placeholder="Без названия" autocomplete="off" />
      <p class="small muted">
        {name.trim()
          ? "Появится сборка со своими мирами, модами и настройками. Одинаковых версий с разными названиями может быть сколько угодно."
          : "Без названия добавится обычная версия."}
      </p>
      <button class="btn solid">{name.trim() ? "Создать сборку" : installed ? "Перейти к версии" : "Скачать"}</button>
    {:else}
      <p class="muted">Выберите версию в списке.</p>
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
  form { padding: 24px 32px; border-top: 1px solid var(--edge); border-left: 1px solid var(--edge); display: flex; flex-direction: column; gap: 10px; }
  .chosen { font-size: 72px; overflow-wrap: anywhere; margin-bottom: 14px; }
  form .btn { margin-top: 10px; }
</style>
