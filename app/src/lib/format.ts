import { t } from "./i18n.svelte";

export const formatDate = (iso: string) =>
  new Intl.DateTimeFormat(t().locale, { day: "numeric", month: "long", year: "numeric" }).format(new Date(iso)).replace(" г.", "");

const number = (n: number, digits: number) =>
  n.toLocaleString(t().locale, { minimumFractionDigits: digits, maximumFractionDigits: digits, useGrouping: false });

export function megabytes(bytes: number): string {
  const mb = bytes / 1024 / 1024;
  return mb >= 1024 ? `${number(mb / 1024, 1)} ${t().gb}` : `${number(mb, mb < 10 ? 1 : 0)} ${t().mb}`;
}

/** 268 886 243 → «269 млн» */
export const compact = (n: number) => new Intl.NumberFormat(t().locale, { notation: "compact" }).format(n);

export const gigabytes = (mb: number) => `${(+(mb / 1024).toFixed(1)).toLocaleString(t().locale, { useGrouping: false })} ${t().gb}`;

export function lastPlayedText(seconds: number | undefined, now = Date.now()): string | null {
  if (!seconds) return null;
  const midnight = (time: number) => new Date(time).setHours(0, 0, 0, 0);
  const days = Math.round((midnight(now) - midnight(seconds * 1000)) / 86_400_000);
  const { today, yesterday, days: ago, on } = t().playing;
  if (days <= 0) return today;
  if (days === 1) return yesterday;
  return days < 30 ? ago(days) : on(formatDate(new Date(seconds * 1000).toISOString()));
}

/** Правило Mojang: 3–16 символов, латиница, цифры и `_` (то же в ядре: `is_valid_username`). */
export const isValidNick = (nick: string) => /^[A-Za-z0-9_]{3,16}$/.test(nick);
