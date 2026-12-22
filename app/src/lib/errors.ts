// Тексты ошибок для людей: что случилось и что делать. Ключ — `kind` из Rust.

import type { AppError } from "./types";

const TEXTS: Record<string, string> = {
  network: "Нет связи с сервером. Проверьте интернет и попробуйте ещё раз.",
  download_failed: "Не удалось скачать файл. Проверьте интернет и запустите ещё раз: загрузка продолжится с того же места.",
  integrity: "Файл скачался с ошибкой. Запустите ещё раз, он загрузится заново.",
  io: "Не получилось записать или прочитать файл. Проверьте свободное место и доступ к папке лаунчера.",
  archive: "Один из файлов игры повреждён. Нажмите «Починить».",
  json: "Один из файлов игры повреждён. Нажмите «Починить».",
  invalid_manifest: "Описание этой версии повреждено. Нажмите «Починить».",
  version_not_found: "Такой версии нет в списке Mojang.",
  java_not_found: "Для этой версии нужна другая Java. Нажмите «Починить», и лаунчер скачает её сам.",
  java_runtime_unavailable: "Mojang не выпускает нужную Java для вашей системы. Установите её сами и укажите в настройках.",
  not_java: "Этот файл не похож на Java. Нужен файл java из папки bin.",
  invalid_nick: "Ник не подходит: нужно от 3 до 16 латинских букв, цифр или знаков _.",
  invalid_name: "Название не подходит: нужно от 1 до 40 символов.",
  instance_not_found: "Папка этой сборки не найдена. Возможно, её удалили вручную.",
  busy: "Сейчас идёт загрузка или игра. Дождитесь окончания и попробуйте снова.",
  trash: "Не удалось переместить папку в корзину. Возможно, она открыта в другой программе.",
  auth_not_configured: "В этой сборке лаунчера вход через Microsoft ещё не подключён.",
  auth_app_not_approved: "Microsoft ещё не разрешила этому лаунчеру вход в Minecraft.",
  auth_app_misconfigured: "Microsoft не принимает вход от этого лаунчера: автору нужно включить «Allow public client flows» в портале Azure.",
  auth_declined: "Вход отменён на странице Microsoft.",
  auth_code_expired: "Код устарел. Начните вход заново.",
  auth_session_expired: "Microsoft просит войти в аккаунт заново.",
  auth_no_xbox_profile: "У аккаунта нет профиля Xbox. Создайте его на xbox.com и войдите снова.",
  auth_region_blocked: "Xbox Live не работает в стране этого аккаунта.",
  auth_child_account: "Это детский аккаунт. Взрослый должен добавить его в семейную группу Microsoft.",
  auth_age_verification: "Microsoft просит подтвердить возраст. Сделайте это на xbox.com и войдите снова.",
  auth_no_minecraft: "На этом аккаунте нет Minecraft: Java Edition.",
};

export const toError = (e: unknown): AppError =>
  e && typeof e === "object" && "kind" in e ? (e as AppError) : { kind: "unknown", message: String(e) };

export const errorText = (e: AppError) => TEXTS[e.kind] ?? `Что-то пошло не так: ${e.message}`;
