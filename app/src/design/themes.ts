// Темы лаунчера. Чтобы добавить свою, допишите строку в PRESETS.
//
// Тема — пара палитр: офлайн — космос вдали от звезды, онлайн — рядом с ней. Оттенки в паре противоположны
// (холодный и тёплый), онлайн ярче. Остальные цвета (подписи, линии, подсветка) вычисляются в `derive`,
// а прозрачность стекла задаётся в base.css.

import { contrast, isDark, mix, readable, toHex, toLab } from "./color";

export interface Palette {
  bg: string;
  ink: string;
  accent: string;
}

export interface Theme {
  preset: string | null;
  offline: Palette;
  online: Palette;
}

export const PRESETS: { id: string; name: string; offline: Palette; online: Palette }[] = [
  {
    id: "star", name: "Звезда",
    offline: { bg: "#081211", ink: "#e4efeb", accent: "#8fd6c4" },
    online: { bg: "#2b100b", ink: "#fff2e6", accent: "#ffb067" },
  },
  {
    id: "aurora", name: "Аврора",
    offline: { bg: "#160d0f", ink: "#f2e7e5", accent: "#dba39b" },
    online: { bg: "#06251d", ink: "#e9fff4", accent: "#83efb4" },
  },
  {
    id: "comet", name: "Комета",
    offline: { bg: "#12100a", ink: "#f0ebdf", accent: "#d3bd8a" },
    online: { bg: "#08262d", ink: "#e8fbff", accent: "#86e6f0" },
  },
  {
    id: "eclipse", name: "Затмение",
    offline: { bg: "#0c0d0d", ink: "#ecedeb", accent: "#c3c9c6" },
    online: { bg: "#2c1c06", ink: "#fff6e0", accent: "#ffd261" },
  },
];

export const DEFAULT_THEME: Theme = { preset: PRESETS[0].id, offline: PRESETS[0].offline, online: PRESETS[0].online };

/** Палитра для другого режима: противоположный оттенок, онлайн чуть светлее и насыщеннее. */
export function opposite({ bg, ink, accent }: Palette, to: "offline" | "online"): Palette {
  const [lift, strength] = to === "online" ? [0.06, 1.7] : [-0.06, 0.6];
  const flip = (hex: string, dl: number, k: number) => {
    const [l, a, b] = toLab(hex);
    return toHex([l + dl, -a * k, -b * k]);
  };
  const nextBg = flip(bg, isDark(bg) ? lift : -lift, strength);
  return { bg: nextBg, ink: readable(flip(ink, 0, 1), nextBg, 9), accent: readable(flip(accent, 0, strength), nextBg) };
}

/** Все цвета интерфейса. Ключ становится CSS-переменной `--<ключ>`. */
export type Tokens = Record<"bg" | "ink" | "accent" | "on-accent" | "muted" | "label" | "line" | "panel" | "hover" | "danger", string>;

export function derive({ bg, ink, accent }: Palette): Tokens {
  const onAccent = contrast(bg, accent) >= contrast(ink, accent) ? bg : ink;
  return {
    bg,
    ink,
    accent,
    "on-accent": readable(onAccent, accent),
    muted: readable(mix(bg, ink, 0.74), bg),
    label: readable(accent, bg, 6),
    line: mix(bg, ink, 0.2),
    panel: mix(bg, ink, 0.05),
    hover: mix(bg, ink, 0.1),
    danger: readable("#e4502f", bg),
  };
}
