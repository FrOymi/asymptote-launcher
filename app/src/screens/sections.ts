/** Разделы настроек. Новый раздел: строка здесь и `<div id=...>` в Settings.svelte. */
export const SECTIONS = [
  { id: "game", name: "Игра" },
  { id: "launcher", name: "Лаунчер" },
  { id: "colors", name: "Цвета" },
  { id: "account", name: "Аккаунт" },
] as const;
