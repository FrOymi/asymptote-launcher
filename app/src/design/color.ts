// Работа с цветом в пространстве OKLab: в нём смешивание не даёт грязно-серых промежуточных тонов,
// а «светлее на столько-то» выглядит одинаково для любого оттенка.

export type Lab = [l: number, a: number, b: number];

const toLinear = (c: number) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
const toGamma = (c: number) => (c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055);
const clamp01 = (v: number) => Math.min(1, Math.max(0, v));

function linearRgb(hex: string): [number, number, number] {
  const n = parseInt(hex.slice(1), 16);
  return [toLinear(((n >> 16) & 255) / 255), toLinear(((n >> 8) & 255) / 255), toLinear((n & 255) / 255)];
}

export function isHex(value: string): boolean {
  return /^#[0-9a-f]{6}$/i.test(value);
}

export function toLab(hex: string): Lab {
  const [r, g, b] = linearRgb(hex);
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ];
}

export function toHex([L, a, b]: Lab): string {
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const rgb = [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
  return "#" + rgb.map((c) => Math.round(clamp01(toGamma(clamp01(c))) * 255).toString(16).padStart(2, "0")).join("");
}

/** Поворачивает оттенок на `degrees`, задаёт светлоту и умножает насыщенность. */
export function rotate(hex: string, degrees: number, lightness: number, saturation: number): string {
  const [, a, b] = toLab(hex);
  const angle = (degrees * Math.PI) / 180;
  const [cos, sin] = [Math.cos(angle) * saturation, Math.sin(angle) * saturation];
  return toHex([lightness, a * cos - b * sin, a * sin + b * cos]);
}

export function mix(from: string, to: string, t: number): string {
  if (t <= 0) return from;
  if (t >= 1) return to;
  const a = toLab(from);
  const b = toLab(to);
  return toHex([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]);
}

/** Контраст по WCAG: от 1 (не видно) до 21. Для текста нужно не меньше 4.5. */
export function contrast(a: string, b: string): number {
  const luminance = (hex: string) => {
    const [r, g, bl] = linearRgb(hex);
    return 0.2126 * r + 0.7152 * g + 0.0722 * bl;
  };
  const [x, y] = [luminance(a), luminance(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

export const isDark = (hex: string) => toLab(hex)[0] < 0.62;

/** Меняет светлоту `color`, пока он не станет читаться на `bg`. Оттенок сохраняется. */
export function readable(color: string, bg: string, minimum = 4.5): string {
  const [, a, b] = toLab(color);
  let l = toLab(color)[0];
  // На средних тонах «тёмный фон» не значит «лучше белый текст», поэтому сравниваем честно.
  const lighter = contrast("#ffffff", bg) > contrast("#000000", bg);
  const step = lighter ? 0.02 : -0.02;
  let result = color;
  while (contrast(result, bg) < minimum && l > 0 && l < 1) {
    l += step;
    // у краёв диапазона насыщенный цвет не помещается в экран: убавляем и её
    result = toHex([l, a * 0.9, b * 0.9]);
  }
  return contrast(result, bg) < minimum ? (lighter ? "#ffffff" : "#000000") : result;
}
