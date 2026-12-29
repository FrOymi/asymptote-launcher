<!-- Моды, ресурспаки и шейдеры: что стоит и поиск на сайте. -->
<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { contentKinds } from "../lib/content.svelte";
  import { compact, megabytes } from "../lib/format";
  import { t } from "../lib/i18n.svelte";
  import { LOADERS } from "../lib/loaders";
  import Check from "../ui/Check.svelte";

  const content = app.content;
  let list = $state<HTMLElement>();

  const kinds = $derived(app.current ? contentKinds(app.current) : []);
  /** Например, «Forge 1.21.1» */
  const place = $derived(app.current?.build?.loader ? `${LOADERS[app.current.build.loader.kind]} ${app.current.versionId}` : (app.current?.versionId ?? ""));
  const running = $derived(!!app.current && app.current.target in app.running);
  const items = $derived.by(() => {
    const text = content.query.trim().toLowerCase();
    return (content.items ?? []).filter((item) => `${item.name} ${item.file}`.toLowerCase().includes(text));
  });

  function onscroll() {
    if (content.onSite && list && list.scrollTop + list.clientHeight > list.scrollHeight - 400) content.site.more();
  }
  // Высокое окно вмещает больше одной страницы: прокрутки не будет, а продолжение нужно.
  $effect(() => {
    if (content.site.found.length) onscroll();
  });
  function top() {
    if (list) list.scrollTop = 0;
  }
</script>

<svelte:window onfocus={() => content.reload()} />

<section>
  <div class="head">
    <div class="kinds">
      {#each kinds as kind (kind)}
        <button class={{ active: content.kind === kind }} aria-pressed={content.kind === kind} onclick={() => (top(), content.show(kind, content.onSite))}>{t().content.kinds[kind]}</button>
      {/each}
    </div>
    <div class="links">
      <button class="link" onclick={() => content.openFolder()}>{t().home.folder}</button>
      <button class="link" onclick={() => (app.screen = "home")}>{t().content.back}</button>
    </div>
    <input
      class="input" type="search" bind:value={content.query} placeholder={t().content.search} aria-label={t().content.search} autocomplete="off" spellcheck="false"
      oninput={() => (top(), content.onSite && content.site.start())}
    />
    <div class="choice">
      <button class={{ active: !content.onSite }} aria-pressed={!content.onSite} onclick={() => (top(), content.show(content.kind, false))}>{t().content.here}</button>
      <button class={{ active: content.onSite }} aria-pressed={content.onSite} onclick={() => (top(), content.show(content.kind, true))}>Modrinth</button>
    </div>
  </div>

  <div class="list" bind:this={list} {onscroll}>
    {#if content.kind === "shaders" && content.shaderMod}
      {const mod = $derived(content.shaderMod)}
      {const progress = $derived(mod.id ? content.progress(mod.id) : null)}
      <p class="note">
        {#if !mod.id}
          {t().content.noShaderMod(place)}
        {:else}
          {t().content.shaderMod(mod.name)}
          {#if progress === null}<button class="link" onclick={() => content.install(mod.id!, mod.name, "mods")}>{t().add.download}</button>{:else}{Math.floor(progress * 100)}%{/if}
        {/if}
      </p>
    {/if}

    {#if content.onSite}
      {#each content.site.found as project (project.id)}
        {const progress = $derived(content.progress(project.id))}
        <div class="row found">
          {#if project.icon}<img src={project.icon} alt="" loading="lazy" />{:else}<span class="blank"></span>{/if}
          <div class="about">
            <p class="line"><button class="name" onclick={() => content.openPage(project)}>{project.title}</button> <span class="muted small">{project.author}, {t().content.downloads(project.downloads, compact(project.downloads))}</span></p>
            <p class="muted small description">{project.description}</p>
          </div>
          {#if project.elsewhere}
            {const { loaders, gameVersion } = $derived(project.elsewhere)}
            <span class="else muted small">{t().content.elsewhere([loaders.map((l) => LOADERS[l]).join(", "), gameVersion].filter(Boolean).join(" "))}</span>
          {:else if progress !== null}
            <button class="btn" title={t().cancel} aria-label={t().cancel} onclick={() => content.cancel(project.id)}>{Math.floor(progress * 100)}%</button>
          {:else if content.have.includes(project.id)}
            <span class="have">{t().content.installed}</span>
          {:else}
            <button class="btn solid" onclick={() => content.install(project.id, project.title)}>{t().add.download}</button>
          {/if}
        </div>
      {/each}
      {#if content.site.failure}
        <p class="note">{content.site.failure}</p>
        <button class="btn again" onclick={() => content.site.retry()}>{t().retry}</button>
      {:else if content.site.searching}
        {#if !content.site.found.length}<p class="note muted">{t().content.searching}</p>{/if}
      {:else if !content.site.found.length}
        <p class="note">{t().content.notFound}</p>
      {/if}
    {:else}
      {#each items as item (item.file)}
        <div class={["row", { off: !item.enabled }]}>
          {#if content.kind === "mods"}
            <Check checked={item.enabled} disabled={running} label={item.name} onchange={() => content.enable(item)} />
          {/if}
          <p class="line" title={item.file}><span class="name">{item.name}</span> <span class="muted small">{item.version ?? ""}</span></p>
          {#if item.wrongLoader}<span class="danger small">{t().content.wrongLoader(LOADERS[item.wrongLoader])}</span>{/if}
          {#if item.conflicts.length}
            {const text = $derived(t().content.clashes(item.conflicts.join(", ")))}
            <span class={["small lack", item.enabled ? "danger" : "muted"]} title={text}>{text}</span>
          {/if}
          {#if item.missing.length}
            <span class={["small lack", item.enabled ? "danger" : "muted"]} title={item.missing.join(", ")}>{t().content.lacks(item.missing.join(", "))}</span>
            <button class="link" disabled={running || content.progress(item.file) !== null} onclick={() => content.installNeeded(item)}>{t().content.fetch}</button>
          {/if}
          <span class="muted small size">{item.size ? megabytes(Math.max(item.size, 104_858)) : ""}</span>
          <button class="link" disabled={running} onclick={() => content.remove(item)}>{t().remove}</button>
        </div>
      {/each}
      {#if content.items && !items.length}
        <p class="note">{content.items.length ? t().content.notFound : t().content.empty}</p>
      {/if}
    {/if}
  </div>
</section>

<style>
  section { height: 100%; padding: 12px 0 0 var(--pad); display: grid; grid-template-rows: auto minmax(0, 1fr); }
  .head { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 18px 24px; align-items: center; padding: 0 32px 18px 0; }
  .kinds { display: flex; gap: clamp(18px, 2.3vw, 26px); }
  .kinds button { white-space: nowrap; font: 420 clamp(36px, 4.2vw, var(--text-xl)) / 48px var(--font-display); color: var(--muted); }
  .kinds button:hover, .kinds .active { color: var(--ink); }
  .links { display: flex; justify-content: flex-end; gap: 24px; }
  .list { overflow-y: auto; border-top: 1px solid var(--edge); margin-left: -16px; padding-bottom: 16px; }
  .row { display: flex; align-items: center; gap: 16px; min-height: 44px; padding: 0 32px 0 16px; }
  .row:hover { background: var(--glass); }
  .line { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .name { font-weight: 500; }
  button.name:hover { text-decoration: underline; text-underline-offset: 4px; }
  .off .name { color: var(--muted); font-weight: 400; }
  .size { min-width: 64px; text-align: right; font-variant-numeric: tabular-nums; }
  .found { padding-block: 12px; }
  .found img, .blank { flex: none; width: 44px; height: 44px; border-radius: var(--radius); background: var(--glass); object-fit: cover; }
  .about { flex: 1; min-width: 0; display: grid; gap: 2px; }
  .description { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; }
  .found .btn, .have, .else { flex: none; width: 124px; padding: 0; text-align: center; font-variant-numeric: tabular-nums; }
  .lack { max-width: 40%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .have { color: var(--label); }
  .note { padding: 24px 16px 16px; }
  .again { margin-left: 16px; }
</style>
