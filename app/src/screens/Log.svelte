<script lang="ts">
  import { app, type Entry } from "../lib/app.svelte";
  import { t } from "../lib/i18n.svelte";
  let { entry, onclose }: { entry: Entry; onclose: () => void } = $props();
  let box: HTMLElement;
  let follow = true; // перестаём прокручивать вниз, если человек сам ушёл выше
  const lines = $derived(app.logs[entry.target] ?? []);

  $effect(() => {
    void lines.length;
    if (follow) box.scrollTop = box.scrollHeight;
  });
  async function copy() {
    await app.attempt(() => navigator.clipboard.writeText(lines.map((l) => l.text).join("\n")));
    app.say(t().log.copied);
  }
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && onclose()} />

<div class="log">
  <header>
    <h1>{t().log.title(entry.title)}</h1>
    <button class="btn" onclick={copy}>{t().log.copy}</button>
    <button class="btn" onclick={onclose}>{t().close}</button>
  </header>
  <pre class="selectable" bind:this={box} onscroll={() => (follow = box.scrollTop + box.clientHeight > box.scrollHeight - 30)}>{#each lines as line, i (i)}<span class={{ danger: line.error || line.text.startsWith("[ERROR]") }}>{line.text + "\n"}</span>{/each}</pre>
</div>

<style>
  .log { position: absolute; inset: 0; display: flex; flex-direction: column; background: var(--bg); }
  header { display: flex; align-items: center; gap: 12px; padding: 12px var(--pad) 20px; }
  h1 { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  pre {
    flex: 1; margin: 0; padding: 16px var(--pad); overflow: auto; background: var(--glass);
    font: 13px / 1.55 var(--font-log); white-space: pre-wrap; overflow-wrap: anywhere;
  }
</style>
