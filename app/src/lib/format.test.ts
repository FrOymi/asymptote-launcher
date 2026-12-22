import { expect, it } from "vitest";
import { gigabytes, isValidNick, lastPlayedText, megabytes, plural } from "./format";

it("склоняет числа", () => {
  const f = (n: number) => plural(n, "день", "дня", "дней");
  expect([1, 2, 5, 11, 12, 21, 22, 111].map(f)).toEqual(["день", "дня", "дней", "дней", "дней", "день", "дня", "дней"]);
});
it("показывает размеры", () => {
  expect(megabytes(1.5 * 1024 * 1024)).toBe("1,5 МБ");
  expect(megabytes(2 * 1024 ** 3)).toBe("2,0 ГБ");
  expect(gigabytes(4096)).toBe("4 ГБ");
  expect(gigabytes(2560)).toBe("2,5 ГБ");
});
it("считает дни по календарю, а не по 24 часа", () => {
  const morning = new Date(2026, 5, 10, 8).getTime();
  expect(lastPlayedText(new Date(2026, 5, 9, 23).getTime() / 1000, morning)).toBe("играли вчера");
  expect(lastPlayedText(new Date(2026, 5, 10, 1).getTime() / 1000, morning)).toBe("играли сегодня");
  expect(lastPlayedText(undefined)).toBeNull();
});
it("проверяет ник как Mojang", () => {
  expect(["Steve", "a_b", "ab", "Иван", "has space"].map(isValidNick)).toEqual([true, true, false, false, false]);
});
