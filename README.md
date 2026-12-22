# Asymptote Launcher

```
asymptote-core/   ядро на Rust: установка и запуск игры, сборки, вход (от интерфейса не зависит)
app/              приложение: src/ — интерфейс (Svelte + TypeScript), src-tauri/ — команды на Rust
installer/        окно установщика для Windows (Rust, без Tauri)
docs/DESIGN.md    как менять дизайн
docs/MICROSOFT.md как подключить вход в аккаунт
```

## Запуск

Нужны Rust, Node.js 22 или новее и [зависимости Tauri](https://v2.tauri.app/start/prerequisites/) (на Windows это Visual Studio Build Tools).

```
cd app
npm install
npm run tauri dev      # запустить лаунчер
npm run setup          # собрать установщик для Windows: src-tauri/target/release/bundle/Asymptote-<версия>-setup.exe
```

Только дизайн, без Rust: `npm run dev` и адрес http://localhost:1420 в браузере. Вместо программы там работает
имитация (`src/lib/mock.ts`): загрузки идут, игра «запускается», вход проходит.

Проверки: `npm test` и `npm run check` в `app`, `cargo test` в `app/src-tauri` и `asymptote-core`.

Проверить приложение целиком без интернета и без скачивания игры можно с поддельным Mojang: инструкция в начале
`asymptote-core/examples/dev_server.rs`. Там же описано, как увести файлы лаунчера в отдельную папку (`ASYMPTOTE_HOME`).

## Где что хранится

| Что | Где (Windows) |
|---|---|
| Сама программа | `%LOCALAPPDATA%\AsymptoteLauncher` или папка, выбранная при установке |
| Настройки, имя аккаунта | `settings.json`, `account.json` рядом с программой |
| Кэш окна (WebView2) | `webview` рядом с программой |
| Игра, сборки, миры | та же папка или выбранная в настройках |
| Токен Microsoft | диспетчер учётных данных Windows, запись `AsymptoteLauncher` |

Внутри папки с игрой:

```
versions/  libraries/  assets/  runtimes/   файлы игры и Java, общие для всех; их можно удалить, лаунчер скачает снова
instances/<версия>/                         миры, моды и настройки версии
instances/<сборка>/                         то же для сборки
```

Раньше обычные версии делили папку `instances/default` или, по желанию, жили в `games/<версия>`. При первом запуске лаунчер
раскладывает эти файлы сам (`asymptote-core/src/old_layout.rs`): мир уходит к версии, в которой его открывали последней, остальное —
к последней запущенной. Ничего не перезаписывается; если в общей папке остались только журналы и настройки игры, она уходит в корзину.

Без установки (`npm run tauri dev`) папка та же: `%LOCALAPPDATA%\AsymptoteLauncher`. Файлы из прежних мест
(`%APPDATA%\AsymptoteLauncher`, `com.asymptote.launcher`) лаунчер переносит сам при первом запуске и ничего не перезаписывает:
если имена совпали или файлы заняты, он продолжает работать с прежней папкой. С другого диска игра не копируется, а остаётся на месте.

## Установщик

`npm run setup` собирает лаунчер, пакует его стандартным установщиком Tauri (NSIS) и кладёт внутрь нашего окна.

- Окно (`installer/`) рисует Direct2D. Оно запускает NSIS без его собственного окна и переводит ошибки на понятный язык.
- Файлы, ярлыки, запись в «Приложениях Windows», WebView2 и удаление делает NSIS. Настройки — `app/src-tauri/tauri.windows.conf.json`,
  дополнения — `app/src-tauri/installer/`.
- Ставится для текущего пользователя, без прав администратора. Программа и игра лежат в одной папке.
- При удалении NSIS запускает лаунчер с ключом `--remove-files` (`src/uninstall.rs`): он стирает всё скачанное. В окне удаления
  сразу стоит галочка про миры, моды и настройки: миры и моды уходят в корзину, папка исчезает целиком. Без галочки они
  остаются. Без окна (`uninstall.exe /S`) они тоже остаются, удаляет их `/S /DELETEAPPDATA`.
- Проверять установку лучше на копии с другим именем, она не заденет настоящую: `npx tauri build --debug --bundles nsis --config`
  с другими `productName` и `identifier`, затем `cargo build --release` в `installer` с переменными `ASYMPTOTE_PAYLOAD` (путь к
  собранному файлу) и `ASYMPTOTE_PRODUCT` (то же имя). `ASYMPTOTE_OLD_HOME` подменяет прежнюю папку лаунчера.
- С ключами (`/S` — без окна, `/D=папка` — последним и без кавычек) и при включённой программе экранного чтения работает
  обычный установщик NSIS.
- Язык окна — как у интерфейса Windows, иначе английский. В отладочной сборке его меняет `ASYMPTOTE_LANGUAGE=0x419` (русский) или `0x409`.
- Номер версии берётся из `tauri.conf.json`.
- Перед сборкой закройте лаунчер, если он запущен из `target/release`: его файл занят.

Цифровой подписи пока нет, поэтому Windows может показать «Windows защитила ваш компьютер»: «Подробнее» → «Выполнить в любом случае».

## Как устроено приложение

```
экраны (src/screens, src/ui)
  → app.svelte.ts   состояние и действия
  → api.ts          список команд
  → commands.rs     команды Tauri
  → asymptote-core
```

Обратно приходят события `job` (загрузка) и `game` (запуск, строки журнала, выход).

**Новая настройка:** поле в `src-tauri/src/settings.rs` (и в `Default`), то же поле в `src/lib/types.ts` и `mock.ts`,
элемент в `src/screens/Settings.svelte`.

**Новая команда:** функция в `commands.rs`, её имя в `main.rs`, строка в `api.ts`, ответ в `mock.ts`.

**Текст:** `src/lib/texts/ru.ts` и `en.ts`, в экранах `t().раздел.ключ`. Тексты ошибок там же, в `errors`; ключ — `kind` из Rust.
Забытый перевод не пропустит `npm run check`.

**Новый язык:** файл в `src/lib/texts`, строка в `src/lib/i18n.svelte.ts`, вариант в `Language` (`src-tauri/src/settings.rs`).
Для установщика — ещё `installer/src/texts.rs`, файл `src-tauri/installer/<Язык>.nsh` и `languages` в `tauri.windows.conf.json`.
Пока человек не выбрал язык в настройках, лаунчер берёт язык интерфейса системы, а если перевода нет — английский.
