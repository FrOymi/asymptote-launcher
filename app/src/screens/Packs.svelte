<!-- Готовые сборки: слева поиск на сайте, справа — что поставить. -->
<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { compact } from "../lib/format";
  import { t } from "../lib/i18n.svelte";
  import { LOADERS } from "../lib/loaders";
  import type { PackVersion } from "../lib/types";
  import Catalog from "../ui/Catalog.svelte";

  const NAME_LIMIT = 40;
  const packs = app.packs;
  const { site } = packs;
  let list = $state<HTMLElement>();
  let picked = $state("");
  let name = $state("");

  const games = $derived(app.manifest?.versions.filter((v) => v.type === "release") ?? []);
  // Сначала то, что просили: стабильная версия для выбранной версии игры.
  const suitable = $derived((packs.versions ?? []).filter((v) => !packs.gameVersion || v.gameVersion === packs.gameVersion));
  const offered = $derived(suitable.length ? suitable : (packs.versions ?? []));
  const version = $derived(offered.find((v) => v.id === picked) ?? offered.find((v) => v.stable) ?? offered[0] ?? null);
  const defaultName = $derived([...(packs.chosen?.title ?? "")].slice(0, NAME_LIMIT).join("").trim());

  /** Например, «Fabric 26.1.2» */
  const madeFor = (v: PackVersion) => [...v.loaders.map((l) => LOADERS[l]), v.gameVersion].join(" ");

  if (!site.found.length) site.start(true);

  function restart(now = false) {
    if (list) list.scrollTop = 0;
    site.start(now);
  }
  function onscroll() {
    if (list && list.scrollTop + list.clientHeight > list.scrollHeight - 400) site.more();
  }
  // Высокое окно вмещает больше одной страницы: прокрутки не будет, а продолжение нужно.
  $effect(() => {
    if (site.found.length) onscroll();
  });
</script>

<Catalog onadd={() => version && void packs.add(version.id, name.trim() || defaultName)}>
  {#snippet search()}
    <!-- svelte-ignore a11y_autofocus -->
    <input class="input" type="search" placeholder={t().add.searchPacks} aria-label={t().add.searchPacks} bind:value={packs.query} oninput={() => restart()} autofocus autocomplete="off" spellcheck="false" />
    <select class="input game" aria-label={t().add.gameVersion} bind:value={packs.gameVersion} onchange={() => restart(true)}>
      <option value="">{t().add.anyGame}</option>
      {#each games as game (game.id)}<option value={game.id}>{game.id}</option>{/each}
    </select>
  {/snippet}
  {#snippet side()}
    {#if packs.chosen}
      <h2>{packs.chosen.title}</h2>
      <button type="button" class="link" onclick={() => packs.openPage(packs.chosen!)}>{t().add.openPage}</button>
      {#if packs.failed}
        <p>{t().add.versionsFailed}</p>
        <button type="button" class="btn" onclick={() => packs.choose(packs.chosen!)}>{t().retry}</button>
      {:else if packs.versions && !version}
        <p>{t().add.noVersions}</p>
      {:else}
        <label class="muted" for="pack-name">{t().add.buildName}</label>
        <input id="pack-name" class="input" bind:value={name} maxlength={NAME_LIMIT} placeholder={defaultName} autocomplete="off" />
        <label class="muted" for="pack-version">{t().add.packVersion}</label>
        <select id="pack-version" class="input" disabled={!version} value={version?.id ?? ""} title={version?.name} onchange={(e) => (picked = e.currentTarget.value)}>
          <!-- Своя кнопка: в поле длинное название обрезается, в списке видно целиком -->
          <button type="button">
            <span class="picked">
              <span class="cut">{version?.name ?? t().add.searching}</span>
              {#if version}<span class="cut muted small">{madeFor(version)}</span>{/if}
            </span>
          </button>
          {#each offered as v (v.id)}<option value={v.id}><span class="both"><span>{v.name}</span> <span class="muted small">{madeFor(v)}</span></span></option>{:else}<option value="">{t().add.searching}</option>{/each}
        </select>
        <button class="btn solid" disabled={!version}>{t().add.download}</button>
      {/if}
    {:else}
      <p class="muted">{t().add.choosePack}</p>
    {/if}
  {/snippet}

  <div class="list" bind:this={list} {onscroll}>
    {#each site.found as pack (pack.id)}
      <button class={["row", { active: packs.chosen?.id === pack.id }]} aria-pressed={packs.chosen?.id === pack.id} onclick={() => ((name = ""), (picked = ""), void packs.choose(pack))}>
        {#if pack.icon}<img src={pack.icon} alt="" loading="lazy" />{:else}<span class="blank"></span>{/if}
        <span class="about">
          <span class="line"><span class="name">{pack.title}</span> <span class="muted small">{pack.author}, {t().content.downloads(pack.downloads, compact(pack.downloads))}</span></span>
          <span class="muted small description">{pack.description}</span>
        </span>
      </button>
    {/each}
    {#if site.failure}
      <p class="note">{site.failure}</p>
      <button class="btn again" onclick={() => site.retry()}>{t().retry}</button>
    {:else if site.searching}
      {#if !site.found.length}<p class="note muted">{t().content.searching}</p>{/if}
    {:else if !site.found.length}
      <p class="note">{t().content.notFound}</p>
    {/if}
  </div>
</Catalog>

<style>
  .game { flex: none; width: 228px; } /* ровно над полями справа */
  #pack-version { height: 58px; }
  #pack-version::picker(select) { width: anchor-size(width); }
  #pack-version option { padding-block: 6px; }
  .picked, .both { flex: 1; min-width: 0; display: grid; text-align: left; line-height: 1.35; }
  .both { overflow-wrap: anywhere; }
  .cut { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  h2 { font: 420 40px / 1 var(--font-display); overflow-wrap: anywhere; }
  .link { align-self: flex-start; margin-bottom: 4px; }
  .list { overflow-y: auto; border-top: 1px solid var(--edge); margin-left: -16px; padding-bottom: 16px; }
  .row { display: flex; align-items: center; gap: 16px; width: 100%; padding: 12px 16px; text-align: left; }
  .row:hover { background: var(--glass); }
  .active, .active:hover { background: linear-gradient(90deg, var(--tint-strong), var(--glass)); box-shadow: inset 1px 0 var(--accent); }
  .active .muted { color: inherit; }
  img, .blank { flex: none; width: 44px; height: 44px; border-radius: var(--radius); background: var(--glass); object-fit: cover; }
  .about { flex: 1; min-width: 0; display: grid; gap: 2px; }
  .line { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .name { font-weight: 500; }
  .description { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; }
  .note { padding: 24px 16px 16px; }
  .again { margin-left: 16px; }
</style>
