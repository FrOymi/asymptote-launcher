// Язык интерфейса. Экраны берут тексты через `t()`: при смене языка они обновляются сами.
// Новый язык: файл в `texts`, строка в `TEXTS` и вариант в `Language` (src-tauri/src/settings.rs).

import en from "./texts/en";
import ru, { type Texts } from "./texts/ru";

export type Language = "ru" | "en";
export const TEXTS: Record<Language, Texts> = { ru, en };
export const LANGUAGES = Object.keys(TEXTS) as Language[];

// До ответа программы (она знает язык Windows и выбор в настройках) спрашиваем у браузера.
let language = $state<Language>(navigator.language.startsWith("ru") ? "ru" : "en");

export const t = (): Texts => TEXTS[language];
export const currentLanguage = () => language;
export function setLanguage(next: Language) {
  language = next;
  if (typeof document !== "undefined") document.documentElement.lang = next;
}
