import { describe, expect, it } from "vitest";
import { contrast, mix, readable, toHex, toLab } from "./color";
import { derive, opposite, PRESETS } from "./themes";

describe("цвет", () => {
  it("переводится в OKLab и обратно без потерь", () => {
    for (const hex of ["#000000", "#ffffff", "#17302c", "#ffd95a", "#c93a20"]) expect(toHex(toLab(hex))).toBe(hex);
    expect(mix("#000000", "#ffffff", 0)).toBe("#000000");
    expect(contrast("#000000", "#ffffff")).toBeCloseTo(21);
  });
  it("readable доводит любой текст до читаемого", () => {
    for (const bg of ["#17302c", "#ffd95a", "#808080", "#ffffff", "#000000"])
      for (const ink of ["#ff0000", "#777777", bg]) expect(contrast(readable(ink, bg), bg)).toBeGreaterThanOrEqual(4.5);
  });
});

describe("темы", () => {
  it("весь текст готовых тем читается", () => {
    for (const p of PRESETS)
      for (const palette of [p.offline, p.online]) {
        const t = derive(palette);
        expect(contrast(t.ink, t.bg), p.name).toBeGreaterThanOrEqual(7);
        expect(contrast(t.muted, t.bg), p.name).toBeGreaterThanOrEqual(4.5);
        expect(contrast(t.label, t.bg), p.name).toBeGreaterThanOrEqual(6);
        // Подпись должна быть заметно тише основного текста, иначе всё сливается в одно.
        expect(contrast(t.ink, t.bg) / contrast(t.muted, t.bg), p.name).toBeGreaterThanOrEqual(1.5);
        expect(contrast(t.danger, t.bg), p.name).toBeGreaterThanOrEqual(4.5);
        expect(contrast(t["on-accent"], t.accent), p.name).toBeGreaterThanOrEqual(4.5);
      }
  });
  it("противоположная палитра меняет оттенок и остаётся читаемой", () => {
    for (const p of PRESETS) {
      const other = opposite(p.offline, "online");
      const [, a, b] = toLab(p.offline.accent);
      const [, a2, b2] = toLab(other.accent);
      expect(a * a2 + b * b2).toBeLessThan(0);
      expect(contrast(other.ink, other.bg)).toBeGreaterThanOrEqual(7);
      expect(contrast(other.accent, other.bg)).toBeGreaterThanOrEqual(4.5);
    }
  });
});
