// Все тексты интерфейса на русском. Ключи и типы отсюда обязательны для остальных языков.

/** plural(5, "день", "дня", "дней") → «дней» */
export function plural(n: number, one: string, few: string, many: string): string {
  const [d, h] = [n % 10, n % 100];
  if (d === 1 && h !== 11) return one;
  return d >= 2 && d <= 4 && (h < 12 || h > 14) ? few : many;
}

const ru = {
  name: "Русский",
  /** Для дат и дробей */
  locale: "ru",
  gb: "ГБ",
  mb: "МБ",
  perSecond: "/с",
  of: "из",

  close: "Закрыть",
  cancel: "Отменить",
  retry: "Попробовать снова",
  remove: "Удалить",
  minimize: "Свернуть",
  maximize: "Развернуть",
  skipIntro: "Пропустить заставку",
  notStarted: "Лаунчер не запустился",
  offline: "Офлайн",
  online: "Онлайн",
  onlineMode: "Онлайн-режим",
  playing: { today: "играли сегодня", yesterday: "играли вчера", days: (n: number) => `играли ${n} ${plural(n, "день", "дня", "дней")} назад`, on: (date: string) => `играли ${date}` },
  kinds: { release: "Релиз", snapshot: "Снапшот", old_beta: "Бета", old_alpha: "Альфа", other: "Другая" },

  library: {
    label: "Мои версии", builds: "Сборки", versions: "Версии", add: "Добавить версию", settings: "Настройки",
    starting: "запуск", running: "играет", notInstalled: "не скачана",
  },

  home: {
    buildOn: (version: string) => `Сборка на ${version}`,
    buildWith: (version: string, loader: string) => `Сборка на ${version} с ${loader}`,
    version: "Версия",
    willDownload: "скачается при первом запуске",
    neverPlayed: "ещё не запускали",
    stages: {
      resolvingVersion: "Готовим список файлов", coreFiles: "Файлы игры", assets: "Звуки и ресурсы", natives: "Системные библиотеки",
      javaRuntime: "Java для этой версии", modLoader: "Загрузчик модов", modpack: "Моды и настройки сборки", done: "Запускаем",
    },
    stopping: "Останавливаем загрузку",
    waiting: "Ждём, пока закончится другая загрузка",
    checking: (what: string) => `Проверяем: ${what}`,
    playAs: "Играть как",
    nick: "ваш ник",
    nickRule: "От 3 до 16 знаков: латинские буквы, цифры и _",
    play: "Играть", starting: "Запуск", inGame: "В игре",
    closeGame: "Закрыть игру", log: "Журнал", openLog: "Открыть журнал", more: "Ещё", folder: "Открыть папку", edit: "Изменить", repair: "Починить",
    crashed: "Игра закрылась с ошибкой. Причина обычно в конце журнала.",
    noList: "Нет списка версий",
    needInternet: "Чтобы скачать первую версию, нужен интернет.",
    loadingList: "Загружаем его с сервера Mojang.",
  },

  log: { title: (what: string) => `Журнал ${what}`, copy: "Скопировать", copied: "Журнал скопирован" },

  add: {
    title: "Добавить версию", tabs: { versions: "Версии", packs: "Сборки" },
    searchPacks: "Найти сборку", gameVersion: "Версия игры", anyGame: "Любая версия игры", choosePack: "Выберите сборку в списке.",
    openPage: "Открыть на Modrinth", packVersion: "Версия сборки", versionsFailed: "Версии сборки не загрузились.", noVersions: "У этой сборки нет файлов для скачивания.",
    search: "Найти, например 1.20", searchLabel: "Поиск версии", list: "Версии",
    filters: { release: "Релизы", snapshot: "Снапшоты", old_beta: "Бета", old_alpha: "Альфа", other: "Другие" },
    installed: "установлена",
    failed: "Список версий не загрузился. Проверьте интернет.",
    loading: "Загружаем список версий.",
    hidden: (id: string, kind: string) => `${id} есть в списке, но этот вид версий сейчас скрыт. Включите «${kind}» выше.`,
    notFound: "Такой версии нет.",
    chooseKinds: "Отметьте выше, какие версии показывать.",
    loader: "Загрузчик модов", noLoader: "Без модов", searching: "Загружаем список", silent: (loader: string) => `${loader}: нет связи`,
    loaderVersion: (loader: string) => `Версия ${loader}`, advised: "советуем",
    buildName: "Название сборки", optional: "Необязательно",
    create: "Создать сборку", go: "Перейти к версии", download: "Скачать",
    choose: "Выберите версию в списке.",
  },

  content: {
    kinds: { mods: "Моды", resourcepacks: "Ресурспаки", shaders: "Шейдеры" },
    back: "Назад", search: "Найти", here: "Установленные",
    empty: "Здесь пока пусто. Перетащите файлы в окно или найдите их на Modrinth.",
    searching: "Ищем", notFound: "Ничего не нашлось.",
    downloads: (n: number, short: string) => `${short} ${n < 1000 ? plural(n, "загрузка", "загрузки", "загрузок") : "загрузок"}`, installed: "Установлено",
    wrongLoader: (loader: string) => `Мод для ${loader}`,
    shaderMod: (mod: string) => `Для шейдеров нужен мод ${mod}.`,
    noShaderMod: (where: string) => `Для ${where} мода с поддержкой шейдеров на Modrinth нет.`,
    elsewhere: (where: string) => `Есть для ${where}`,
    lacks: (mods: string) => `Не хватает: ${mods}`, fetch: "Докачать",
    clashes: (mods: string) => `Не работает вместе с ${mods}`,
    drop: (name: string) => `Отпустите, чтобы добавить в «${name}»`,
  },

  edit: { title: "Изменить сборку", name: "Название", memory: "Память", asInSettings: "как в настройках", save: "Сохранить", keep: "Не менять" },

  removal: {
    build: "Удалить сборку?",
    version: (id: string) => `Удалить ${id}?`,
    buildNote: (name: string) => `«${name}» уйдёт в корзину вместе с мирами и модами.`,
    usedBy: (names: string) => `На ней работают сборки: ${names}.`,
    worlds: "Переместить в корзину и миры этой версии",
    keep: "Оставить",
  },

  memory: {
    label: "Память",
    reset: (amount: string, what: string) => `Вернуть ${amount} (${what})`,
    tooMuch: "Системе останется мало памяти, компьютер может тормозить.",
  },

  settings: {
    title: "Настройки", sections: "Разделы настроек", back: "Назад к версиям",
    game: "Игра", launcher: "Лаунчер", colors: "Цвета", account: "Аккаунт",
    memory: "Память", advised: "советуем",
    window: "Окно игры", customSize: "Задать размер окна", width: "Ширина", height: "Высота", by: "на",
    hide: "Прятать лаунчер, пока игра запущена",
    java: "Для опытных: Java и её параметры",
    javaAuto: "Лаунчер сам подбирает и скачивает Java для каждой версии.",
    javaOwn: "Эта Java включится для всех версий. Старым нужна Java 8, новым более свежая.",
    javaPick: "Выбрать свою Java", javaReset: "Вернуть автоматический выбор", javaArgs: "Дополнительные параметры Java",
    language: "Язык",
    folder: "Папка лаунчера",
    nonAscii: "В пути есть нелатинские буквы. Старые версии игры могут не запуститься, лучше выбрать папку вроде D:\\Games\\Asymptote.",
    pickFolder: "Выбрать другую", openFolder: "Открыть", resetFolder: "Вернуть стандартную",
    folderNote: "Миры и версии останутся в старой папке.",
    repair: "Починка", repairNote: "Если игра не запускается, попробуйте это.", repairing: "Проверяем файлы", repairButton: "Починить лаунчер",
    animation: "Анимация", intro: "Показывать заставку при запуске", animations: "Включить анимации", animationsNote: "Выключите, если лаунчер тормозит.",
    /** Дальше идёт ник */
    signedInAs: "Вы вошли как",
    otherAccount: "Войти в другой аккаунт", signOut: "Выйти",
    accountNote: "Войдите, если у вас куплен Minecraft.", signIn: "Войти через Microsoft",
    legal: "Не является продуктом Mojang или Microsoft.",
  },

  colors: {
    presets: "Готовые пары", own: "Свои цвета", whichMode: "Какой режим настраиваем",
    names: { star: "Звезда", aurora: "Аврора", comet: "Комета", eclipse: "Затмение" } as Record<string, string>,
    bg: "Фон", ink: "Текст", accent: "Кнопки и линии",
    unreadable: "Текст сливается с фоном.", fix: "Исправить цвет текста",
    opposite: { offline: "Подобрать противоположный офлайн", online: "Подобрать противоположный онлайн" },
  },

  login: {
    title: "Вход в аккаунт",
    again: "Microsoft просит войти заново.", signIn: "Войти", later: "Позже",
    window: "Войдите в окне Microsoft.", useCode: "Не получается? Войти по коду",
    enterCode: "Введите этот код на странице Microsoft.", copied: "Код скопирован, вставьте его в браузере.",
    openAgain: "Открыть ещё раз", copyAndOpen: "Скопировать и открыть страницу",
    gettingCode: "Получаем код для входа.",
  },

  update: {
    title: (version: string) => `Вышла версия ${version}`,
    note: "Лаунчер перезапустится сам.",
    install: "Обновить", later: "Не сейчас", silent: "Больше не напоминать",
    loading: (percent: number) => `Скачиваем обновление: ${percent}%`,
  },

  say: {
    signedIn: (name: string) => `Вы вошли как ${name}.`,
    notRemembered: "Система не дала сохранить вход: после перезапуска понадобится войти снова.",
    howToGoOnline: "Чтобы играть онлайн, переключите режим внизу слева.",
    signedOut: "Вы вышли из аккаунта",
    disconnected: "Нет связи с Microsoft: на серверы с проверкой аккаунта зайти не получится.",
    repaired: (what: string) => `${what}: файлы проверены и исправны`,
    launcherRepaired: "Лаунчер починен: все установленные версии проверены",
    launcherCleaned: "Лаунчер починен: временные файлы убраны",
    buildRemoved: (name: string) => `Сборка «${name}» в корзине`,
    versionRemoved: (id: string) => `Версия ${id} удалена`,
    contentRemoved: (name: string) => `«${name}» в корзине`,
    alsoInstalled: (what: string, others: string) => `Вместе с ${what} установлено: ${others}.`,
    missing: (what: string, others: string) => `Для ${what} нужно ещё: ${others}. Подходящей версии на Modrinth нет.`,
    turnedOff: (what: string, others: string) => `${what} пока выключен: ему нужны моды, которых нет на Modrinth (${others}).`,
    clashes: (what: string, others: string) => `${what} выключен: он не работает вместе с ${others}.`,
    folderChanged: "Папка изменена",
    javaChosen: (major: number) => `Выбрана Java ${major}`,
  },

  unknownError: (message: string) => `Что-то пошло не так: ${message}`,
  /** Что случилось и что делать. Ключ — `kind` из Rust. */
  errors: {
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
    loader_failed: "Не удалось установить загрузчик модов. Попробуйте ещё раз или выберите другую его версию.",
    unsupported_content: "Подходят моды .jar и архивы .zip с ресурспаками или шейдерами.",
    mods_need_loader: "Моды работают только в сборке с загрузчиком модов.",
    nothing_suitable: "Для этой версии игры файла на сайте нет.",
    broken_modpack: "Не получилось прочитать файл сборки. Попробуйте другую её версию.",
    busy: "Сейчас идёт загрузка или игра. Дождитесь окончания и попробуйте снова.",
    trash: "Не удалось переместить в корзину. Возможно, файлы открыты в другой программе.",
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
  },
};

export type Texts = typeof ru;
export default ru;
