<!-- Кнопка «Ещё» с меню редких действий. Меню открывается сбоку и не закрывает ни «Играть», ни саму кнопку. -->
<script lang="ts">
  import { t } from "../lib/i18n.svelte";
  let { actions }: { actions: { label: string; run: () => void }[] } = $props();
  const id = $props.id();
  let button: HTMLButtonElement;
  let menu: HTMLElement;
  let open = $state(false);

  function place() {
    const box = button.getBoundingClientRect();
    menu.style.left = `${box.right + 14}px`;
    menu.style.top = `${Math.min(box.top - 12, innerHeight - menu.offsetHeight - 12)}px`;
  }
  function onkeydown(e: KeyboardEvent) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const all = [...menu.querySelectorAll("button")];
    all.at((all.indexOf(document.activeElement as HTMLButtonElement) + step) % all.length)?.focus();
  }
</script>

<svelte:window onresize={() => open && menu.hidePopover()} />

<button class="link" bind:this={button} popovertarget={id} aria-expanded={open}>{t().home.more}</button>
<div {id} popover="auto" role="menu" tabindex="-1" bind:this={menu} {onkeydown} ontoggle={(e) => ((open = e.newState === "open"), open && (place(), menu.querySelector("button")?.focus()))}>
  {#each actions as action (action.label)}
    <button role="menuitem" onclick={() => (menu.hidePopover(), action.run())}>{action.label}</button>
  {/each}
</div>

<style>
  div {
    position: fixed; inset: auto; margin: 0; padding: 4px; min-width: 180px; color: var(--ink); text-shadow: none;
    background: var(--panel); border: 1px solid var(--edge); border-radius: var(--radius);
  }
  div button { display: block; width: 100%; padding: 8px 12px; text-align: left; border-radius: var(--radius); }
  div button:hover, div button:focus-visible { background: var(--hover); outline: none; }
</style>
