import type { VersionKind } from "./types";

export const KIND_NAMES: Record<VersionKind, string> = {
  release: "Релиз",
  snapshot: "Снапшот",
  old_beta: "Бета",
  old_alpha: "Альфа",
  other: "Другая",
};

const date = new Intl.DateTimeFormat("ru", { day: "numeric", month: "long", year: "numeric" });
export const formatDate = (iso: string) => date.format(new Date(iso)).replace(" г.", "");

export function megabytes(bytes: number): string {
  const mb = bytes / 1024 / 1024;
  return mb >= 1024 ? `${(mb / 1024).toFixed(1).replace(".", ",")} ГБ` : `${mb < 10 ? mb.toFixed(1).replace(".", ",") : Math.round(mb)} МБ`;
}

export const gigabytes = (mb: number) => `${(mb / 1024).toFixed(1).replace(".0", "").replace(".", ",")} ГБ`;

/** plural(5, "версия", "версии", "версий") → «версий» */
export function plural(n: number, one: string, few: string, many: string): string {
  const [d, h] = [n % 10, n % 100];
  if (d === 1 && h !== 11) return one;
  return d >= 2 && d <= 4 && (h < 12 || h > 14) ? few : many;
}

export function lastPlayedText(seconds: number | undefined, now = Date.now()): string | null {
  if (!seconds) return null;
  const midnight = (t: number) => new Date(t).setHours(0, 0, 0, 0);
  const days = Math.round((midnight(now) - midnight(seconds * 1000)) / 86_400_000);
  if (days <= 0) return "играли сегодня";
  if (days === 1) return "играли вчера";
  if (days < 30) return `играли ${days} ${plural(days, "день", "дня", "дней")} назад`;
  return `играли ${formatDate(new Date(seconds * 1000).toISOString())}`;
}

/** Правило Mojang: 3–16 символов, латиница, цифры и `_` (то же в ядре: `is_valid_username`). */
export const isValidNick = (nick: string) => /^[A-Za-z0-9_]{3,16}$/.test(nick);
