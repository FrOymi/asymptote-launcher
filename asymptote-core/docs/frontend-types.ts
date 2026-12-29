// TypeScript-типы для данных, которые ядро отдаёт фронтенду (JSON, camelCase).
//
// Формат закреплён тестами в tests/api_contract.rs: если там что-то меняется, меняйте и этот файл.

// ---- прогресс установки (событие, которое вы эмитите из колбэка ProgressCallback) ----

export type InstallStage =
  | "resolvingVersion" // скачиваем и разбираем манифесты
  | "coreFiles"        // client.jar, библиотеки, конфиг логов, индекс ассетов
  | "assets"           // звуки, языки и т.д.
  | "natives"          // распаковка нативных библиотек (старые версии)
  | "javaRuntime"      // скачивание Java от Mojang (только если её ещё нет)
  | "modpack"          // моды и настройки готовой сборки
  | "modLoader"        // Forge и NeoForge собирают свои файлы
  | "done";

export type ProgressEvent =
  | { event: "stage"; stage: InstallStage }
  | { event: "download"; doneFiles: number; totalFiles: number; doneBytes: number; totalBytes: number };

// ---- игра (GameManager) ----

export type GameId = number;

export type GameEvent =
  | { event: "started"; gameId: GameId; pid: number | null; version: string }
  // окно игры появилось на экране; если игра закрылась раньше, события не будет
  | { event: "windowShown"; gameId: GameId }
  | { event: "log"; gameId: GameId; stream: "stdout" | "stderr"; line: string }
  // killed: игру остановили через kill; exitCode бывает null, если процесс убит сигналом
  | { event: "exited"; gameId: GameId; exitCode: number | null; killed: boolean };

export interface RunningGameInfo {
  gameId: GameId;
  version: string;
  pid: number | null;
}

// ---- ошибки: команда Tauri при ошибке отклоняет промис таким объектом ----

export type CoreErrorKind =
  | "io"
  | "network"
  | "json"
  | "archive"
  | "no_data_dir"
  | "version_not_found"
  | "invalid_manifest"
  | "unsupported"
  | "download_failed"
  | "integrity"
  | "java_not_found"
  | "java_runtime_unavailable"
  | "invalid_name"
  | "instance_not_found"
  | "loader_failed"
  | "unsupported_content"   // файл не похож ни на мод, ни на ресурспак, ни на шейдеры
  | "mods_need_loader"
  | "nothing_suitable"      // на сайте нет файла для этой версии игры
  | "broken_modpack"
  // вход через Microsoft
  | "auth_not_configured"
  | "auth_app_not_approved"
  | "auth_app_misconfigured"
  | "auth_declined"
  | "auth_code_expired"
  | "auth_session_expired"
  | "auth_no_xbox_profile"
  | "auth_region_blocked"
  | "auth_child_account"
  | "auth_age_verification"
  | "auth_no_minecraft"
  | "auth_failed"
  | "cancelled";

export interface CoreError {
  kind: CoreErrorKind; // стабильный идентификатор: по нему строят логику и локализацию
  message: string;     // текст для логов (на английском)
}

// ---- настройки запуска: можно присылать только изменённые поля ----

export interface LaunchSettings {
  javaPath: string | null;       // null — подобрать Java автоматически
  minMemoryMb: number | null;
  maxMemoryMb: number | null;
  extraJvmArgs: string[];
  extraGameArgs: string[];
  resolution: { width: number; height: number } | null;
  launcherName: string;
  launcherVersion: string;
}

// ---- сборки и загрузчики модов ----

export type LoaderKind = "fabric" | "quilt" | "forge" | "neoforge";

export interface Loader {
  kind: LoaderKind;
  version: string;
}

export interface Instance {
  id: string;                    // имя папки
  name: string;
  versionId: string;             // версия игры
  loader: Loader | null;         // null — игра без модов
  // готовая сборка с Modrinth; ready: false — содержимое ещё не скачано, загрузчик неизвестен
  pack: { project: string; version: string; ready: boolean } | null;
  maxMemoryMb: number | null;
  createdAt: number;             // секунды с 1970 года
}

/** Версия готовой сборки. */
export interface PackVersion {
  id: string;
  name: string;
  gameVersion: string;
  loaders: LoaderKind[];
  stable: boolean;               // не альфа и не бета
}

export interface LoaderChoice {
  kind: LoaderKind;
  versions: string[];            // от новых к старым; пусто — сайт не ответил
  recommended: string | null;
}

// ---- список версий Mojang ----

export type VersionKind = "release" | "snapshot" | "old_beta" | "old_alpha" | "other";

export interface VersionEntry {
  id: string;
  type: VersionKind;
  url: string;
  sha1: string | null;
  releaseTime: string | null;
}

export interface VersionManifest {
  latest: { release: string; snapshot: string };
  versions: VersionEntry[];
}

// ---- моды, ресурспаки, шейдеры ----

export type ContentKind = "mods" | "resourcepacks" | "shaders";

export interface ContentItem {
  file: string;                  // имя файла в папке, оно же ключ для действий
  name: string;
  version: string | null;
  size: number;                  // 0 у папок
  enabled: boolean;
  wrongLoader: LoaderKind | null; // мод для другого загрузчика
  missing: string[];             // id модов, без которых игра не запустится
  conflicts: string[];           // названия включённых модов, вместе с которыми игра не запустится
}

export interface FoundProject {
  id: string;
  title: string;
  description: string;
  author: string;
  icon: string | null;
  downloads: number;
  // сюда не поставить, но есть для другой версии игры или загрузчика
  elsewhere: { gameVersion: string; loaders: LoaderKind[] } | null;
}

export interface SearchPage {
  found: FoundProject[];
  total: number;
}

export interface InstalledContent {
  names: string[];               // первое — выбранное, остальное понадобилось ему
  missing: string[];             // нужное, чего на сайте нет
  conflicts: string[];           // стоящие моды, с которыми новый не уживается
  disabled: boolean;             // из-за этого мод выключен
}

export interface ShaderMod {
  id: string | null;             // null — для этой версии игры его нет
  name: string;
}
