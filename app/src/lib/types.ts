// Данные, которыми обмениваются интерфейс и программа (JSON, camelCase).
// Rust-сторона: asymptote-core/docs/frontend-types.ts, src-tauri/src/settings.rs, src-tauri/src/commands.rs.

import type { Theme } from "../design/themes";
import type { Language } from "./i18n.svelte";

export type Mode = "offline" | "online";
export type VersionKind = "release" | "snapshot" | "old_beta" | "old_alpha" | "other";

export interface VersionEntry {
  id: string;
  type: VersionKind;
  releaseTime: string | null;
}
export interface Manifest {
  latest: { release: string; snapshot: string };
  versions: VersionEntry[];
}

export type LoaderKind = "fabric" | "quilt" | "forge" | "neoforge";
export interface Loader {
  kind: LoaderKind;
  version: string;
}
/** Пустой список версий — сайт загрузчика не ответил. */
export interface LoaderChoice {
  kind: LoaderKind;
  versions: string[];
  recommended: string | null;
}

/** Версия готовой сборки */
export interface PackVersion {
  id: string;
  name: string;
  gameVersion: string;
  loaders: LoaderKind[];
  stable: boolean;
}

/** Сборка: своя папка с мирами и модами поверх общей версии. */
export interface Build {
  id: string;
  name: string;
  versionId: string;
  /** `null` — игра без модов */
  loader: Loader | null;
  /** Готовая сборка с сайта. Пока `ready: false`, её загрузчик ещё неизвестен */
  pack: { project: string; version: string; ready: boolean } | null;
  maxMemoryMb: number | null;
  createdAt: number;
  /** Всё скачано, можно играть */
  installed: boolean;
}
export interface Library {
  installed: string[];
  builds: Build[];
}

export type ContentKind = "mods" | "resourcepacks" | "shaders";
export interface ContentItem {
  /** Имя файла, оно же ключ */
  file: string;
  name: string;
  version: string | null;
  size: number;
  enabled: boolean;
  /** Мод сделан для этого загрузчика и здесь не заработает */
  wrongLoader: LoaderKind | null;
  /** Id модов, без которых игра не запустится */
  missing: string[];
  /** Включённые моды, вместе с которыми игра не запустится */
  conflicts: string[];
}
export interface FoundProject {
  id: string;
  title: string;
  description: string;
  author: string;
  icon: string | null;
  downloads: number;
  /** Сюда не поставить, но есть для другой версии игры или загрузчика */
  elsewhere: { gameVersion: string; loaders: LoaderKind[] } | null;
}

export interface InstalledContent {
  names: string[];
  missing: string[];
  /** Стоящие моды, с которыми новый не уживается */
  conflicts: string[];
  /** Мод выключен: с ним игра не запустилась бы */
  disabled: boolean;
}
/** `id: null` — для этой версии игры такого мода нет */
export interface ShaderMod {
  id: string | null;
  name: string;
}

export interface Filter {
  release: boolean;
  snapshot: boolean;
  oldBeta: boolean;
  oldAlpha: boolean;
}

export interface Settings {
  /** `null` — язык системы */
  language: Language | null;
  mode: Mode;
  nick: string;
  lastTarget: string | null;
  lastPlayed: Record<string, number>;
  filter: Filter;
  maxMemoryMb: number | null;
  resolution: { width: number; height: number } | null;
  javaPath: string | null;
  jvmArgs: string;
  afterLaunch: "keep" | "hide";
  animations: boolean;
  introAnimation: boolean;
  theme: Theme | null;
  /** Предлагать новую версию лаунчера при запуске */
  updateReminders: boolean;
  dataDir: string | null;
}

export interface Profile {
  uuid: string;
  name: string;
}

export interface Bootstrap {
  settings: Settings;
  library: Library;
  manifest: Manifest | null;
  account: Profile | null;
  running: { gameId: number; target: string }[];
  dataDir: string;
  nonAsciiPath: boolean;
  microsoftReady: boolean;
  totalMemoryMb: number;
  recommendedMemoryMb: number;
  os: string;
  systemLanguage: Language;
  appVersion: string;
}

export type Stage = "resolvingVersion" | "coreFiles" | "assets" | "natives" | "javaRuntime" | "modLoader" | "modpack" | "done";
export type JobEvent = { target: string } & (
  | { event: "stage"; stage: Stage }
  | { event: "download"; doneFiles: number; totalFiles: number; doneBytes: number; totalBytes: number }
);
export type GameEvent = { target: string; gameId: number } & (
  | { event: "started"; pid: number | null; version: string }
  | { event: "windowShown" }
  | { event: "log"; stream: "stdout" | "stderr"; line: string }
  | { event: "exited"; exitCode: number | null; killed: boolean }
);

export interface DeviceCode {
  userCode: string;
  verificationUri: string;
  expiresIn: number;
}

export interface AppError {
  kind: string;
  message: string;
}
