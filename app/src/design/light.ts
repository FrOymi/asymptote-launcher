// Свет: плавный переход между офлайн- и онлайн-палитрой.
//
// `level` — сила звезды: 0 — офлайн, 1 — онлайн. Каждый кадр цвета смешиваются по этому числу и
// записываются в CSS-переменные, поэтому компоненты о режимах ничего не знают.

import { mix, toHex, toLab } from "./color";
import { derive, type Theme, type Tokens } from "./themes";

/** Звезда разгорается дольше, чем гаснет. */
const TURN_ON_MS = 1800;
const TURN_OFF_MS = 950;

type Listener = (tokens: Tokens, level: number) => void;

let theme: Theme;
/** Готовые палитры темы: во время перехода они нужны каждый кадр, а меняются только вместе с темой. */
let ends: { off: Tokens; on: Tokens };
let level = 0;
let frame = 0;
const listeners = new Set<Listener>();

const smooth = (t: number) => t * t * (3 - 2 * t);
const window01 = (t: number, from: number, to: number) => smooth(Math.min(1, Math.max(0, (t - from) / (to - from))));

/** Звезда сначала краснеет и лишь потом светит в полную силу: на полпути добавляем тёплый оттенок. */
function warm(color: string, t: number): string {
  const heat = Math.sin(Math.PI * t);
  if (heat < 0.01) return color;
  const [l, a, b] = toLab(color);
  return toHex([l, a + 0.03 * heat, b + 0.012 * heat]);
}

function tokensAt(t: number): Tokens {
  const { off, on } = ends;
  // На полпути фон обязан сравняться с текстом. Чтобы текст пропал лишь на мгновение, он меняется быстрее фона.
  const swap = window01(t, 0.4, 0.62);
  const quick = new Set<keyof Tokens>(["ink", "muted", "label", "on-accent", "danger"]);
  const out = {} as Tokens;
  for (const key of Object.keys(off) as (keyof Tokens)[]) {
    out[key] = quick.has(key) ? mix(off[key], on[key], swap) : mix(off[key], on[key], t);
    if (key === "bg" || key === "panel" || key === "hover" || key === "line") out[key] = warm(out[key], t);
  }
  return out;
}

function apply() {
  const tokens = tokensAt(level);
  const root = document.documentElement;
  for (const [name, value] of Object.entries(tokens)) root.style.setProperty(`--${name}`, value);
  listeners.forEach((listener) => listener(tokens, level));
}

export function setTheme(next: Theme) {
  theme = next;
  ends = { off: derive(theme.offline), on: derive(theme.online) };
  apply();
}

export function setLight(target: number, instant = false) {
  cancelAnimationFrame(frame);
  if (instant || matchMedia("(prefers-reduced-motion: reduce)").matches) {
    level = target;
    apply();
    return;
  }
  const from = level;
  if (from === target) return;
  const duration = (target > from ? TURN_ON_MS : TURN_OFF_MS) * Math.max(0.35, Math.abs(target - from));
  const start = performance.now();
  const tick = (now: number) => {
    const t = Math.min(1, Math.max(0, (now - start) / duration));
    level = from + (target - from) * smooth(t);
    apply();
    if (t < 1) frame = requestAnimationFrame(tick);
  };
  frame = requestAnimationFrame(tick);
}

export function onLight(listener: Listener): () => void {
  listeners.add(listener);
  if (theme) listener(tokensAt(level), level);
  return () => listeners.delete(listener);
}
