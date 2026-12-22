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

/** Сборка: своя папка с мирами и модами поверх общей версии. */
export interface Build {
  id: string;
  name: string;
  versionId: string;
  maxMemoryMb: number | null;
  createdAt: number;
}
export interface Library {
  installed: string[];
  builds: Build[];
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
  introAnimation: boolean;
  liveBackground: boolean;
  theme: Theme | null;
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

export type Stage = "resolvingVersion" | "coreFiles" | "assets" | "natives" | "javaRuntime" | "done";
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
