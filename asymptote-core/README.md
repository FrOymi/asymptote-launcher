# asymptote-core

Ядро Asymptote Launcher: установка и запуск Minecraft. Не зависит от Tauri: прогресс, логи и события
игры приходят через колбэки, ошибки и данные сериализуются в JSON.

* Версии: от самых ранних (проверено автором, например `rd-132211`) до новейших; старые форматы ассетов
  (`virtual`, `map_to_resources`) поддержаны. Ручные проверки выборочные, на Windows; полного перебора версий не было.
* Java подбирается и скачивается автоматически (рантаймы Mojang), либо берётся указанная в настройках / из системы.
* Установка с проверкой файлов, прогрессом и отменой; режим «проверить файлы игры»; запуск и список версий без интернета.

## Быстрый старт

```
cargo test                                   # все тесты, интернет не нужен
cargo run --example launch -- 1.7.10 Steve   # установить (если нужно) и запустить
```

```rust
let core = Core::new(LauncherPaths::default_location()?)?;
let version = core.ensure_installed("1.7.10", noop_progress(), CancellationToken::new()).await?;
let game = core.launch(&version, &Account::offline("Steve"), &core.plain_game_dir("1.7.10")?,
                       &LaunchSettings::default(), Arc::new(|l| println!("{}", l.line))).await?;
```

## Документация

| Файл | Для чего |
|---|---|
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | Как устроен код: карта файлов, порядок чтения, потоки данных, рецепты «как добавить X» |
| [`docs/frontend-types.ts`](docs/frontend-types.ts) | TypeScript-типы данных, которые ядро отдаёт фронтенду |

## Структура

```
src/                 код ядра (см. docs/ARCHITECTURE.md)
examples/launch.rs           консольный запуск
examples/dev_server.rs        поддельный Mojang для работы над интерфейсом
examples/version_matrix.rs   диагностика: разбор манифестов всех версий и пробный запуск (нужен интернет)
tests/               тесты: поддельный Mojang (tests/common), сборка команды, установка Java, фасад, контракт с фронтендом
docs/                документация
```

## Статус

Сделано: установка и запуск, старые и новые форматы манифестов, `inheritsFrom` (формат Fabric/Quilt),
Java от Mojang, офлайн-аккаунт, вход через Microsoft, сборки, моды и поиск на Modrinth, удаление и починка, загрузчики модов (Fabric, Quilt, Forge, NeoForge),
менеджер запущенных игр, типизированные ошибки с путями файлов.

Не сделано: `lzma`-загрузка рантаймов.
Вход через Microsoft написан, но на настоящих серверах ещё не проверялся.
