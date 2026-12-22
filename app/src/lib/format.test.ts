import { beforeEach, expect, it } from "vitest";
import { formatDate, gigabytes, isValidNick, lastPlayedText, megabytes } from "./format";
import { setLanguage } from "./i18n.svelte";
import en from "./texts/en";
import ru, { plural } from "./texts/ru";

const morning = new Date(2026, 5, 10, 8).getTime();
const played = (month: number, day: number, hour: number) => lastPlayedText(new Date(2026, month, day, hour).getTime() / 1000, morning);

beforeEach(() => setLanguage("ru"));

it("склоняет числа", () => {
  const f = (n: number) => plural(n, "день", "дня", "дней");
  expect([1, 2, 5, 11, 12, 21, 22, 111].map(f)).toEqual(["день", "дня", "дней", "дней", "дней", "день", "дня", "дней"]);
});
it("показывает размеры", () => {
  expect(megabytes(1.5 * 1024 * 1024)).toBe("1,5 МБ");
  expect(megabytes(74.4 * 1024 * 1024)).toBe("74 МБ");
  expect(megabytes(2 * 1024 ** 3)).toBe("2,0 ГБ");
  expect(gigabytes(4096)).toBe("4 ГБ");
  expect(gigabytes(2560)).toBe("2,5 ГБ");
});
it("считает дни по календарю, а не по 24 часа", () => {
  expect(played(5, 9, 23)).toBe("играли вчера");
  expect(played(5, 10, 1)).toBe("играли сегодня");
  expect(played(5, 7, 1)).toBe("играли 3 дня назад");
  expect(lastPlayedText(undefined)).toBeNull();
});
it("пишет числа и даты по-английски", () => {
  setLanguage("en");
  expect(megabytes(1.5 * 1024 * 1024)).toBe("1.5 MB");
  expect(gigabytes(2560)).toBe("2.5 GB");
  expect(formatDate("2026-03-24T12:00:00+00:00")).toBe("24 March 2026");
  expect(played(5, 7, 1)).toBe("played 3 days ago");
  expect(played(2, 24, 12)).toBe("played on 24 March 2026");
});
it("в английском не осталось русского, а ошибки переведены все", () => {
  // Функции вызываем с латинским именем: проверяем и собранные ими фразы.
  const texts = (value: unknown): string[] =>
    typeof value === "function" ? [String(value("x", "x"))] : typeof value === "object" ? Object.values(value!).flatMap(texts) : [String(value)];
  expect(texts(en).filter((text) => /[а-яё]/i.test(text))).toEqual([]);
  expect(texts(en)).toHaveLength(texts(ru).length);
  expect(Object.keys(en.errors)).toEqual(Object.keys(ru.errors));
});
it("проверяет ник как Mojang", () => {
  expect(["Steve", "a_b", "ab", "Иван", "has space"].map(isValidNick)).toEqual([true, true, false, false, false]);
});
