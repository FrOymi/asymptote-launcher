# Asymptote Launcher

```
asymptote-core/   ядро на Rust: установка и запуск игры, сборки, вход (от интерфейса не зависит)
app/              приложение: src/ — интерфейс (Svelte + TypeScript), src-tauri/ — команды на Rust
docs/DESIGN.md    как менять дизайн
docs/MICROSOFT.md как подключить вход в аккаунт
```

## Запуск

Нужны Rust, Node.js 22 или новее и [зависимости Tauri](https://v2.tauri.app/start/prerequisites/) (на Windows это Visual Studio Build Tools).

```
cd app
npm install
npm run tauri dev      # запустить лаунчер
npm run tauri build    # собрать установщик, он появится в src-tauri/target/release/bundle
```

Только дизайн, без Rust: `npm run dev` и адрес http://localhost:1420 в браузере. Вместо программы там работает
имитация (`src/lib/mock.ts`): загрузки идут, игра «запускается», вход проходит.

Проверки: `npm test` и `npm run check` в `app`, `cargo test` в `app/src-tauri` и `asymptote-core`.

Проверить приложение целиком без интернета и без скачивания игры можно с поддельным Mojang: инструкция в начале
`asymptote-core/examples/dev_server.rs`. Там же описано, как увести файлы лаунчера в отдельную папку (`ASYMPTOTE_HOME`).

## Где что хранится

| Что | Где (Windows) |
|---|---|
| Настройки, имя аккаунта | `%APPDATA%\AsymptoteLauncher\settings.json`, `account.json` |
| Игра, сборки, миры | та же папка или выбранная в настройках |
| Кэш окна (WebView2) | `%LOCALAPPDATA%\com.asymptote.launcher`, заводит сама Windows |
| Токен Microsoft | диспетчер учётных данных Windows, запись `AsymptoteLauncher` |

Внутри папки с игрой:

```
versions/  libraries/  assets/  runtimes/   файлы игры и Java, общие для всех; их можно удалить, лаунчер скачает снова
instances/default/                          миры и моды обычных версий
instances/<сборка>/                         миры и моды сборки
games/<версия>/                             миры и моды версии, если включена «Своя папка для каждой версии»
```

Переключение «своей папки» ничего не переносит и не удаляет. Его можно менять и во время загрузки: папка выбирается в момент
запуска игры. Прежняя папка `com.asymptote.launcher` при первом запуске переименовывается в `AsymptoteLauncher`.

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

**Текст ошибки:** `src/lib/errors.ts`.
