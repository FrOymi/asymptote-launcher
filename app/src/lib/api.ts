// Единственное место, где интерфейс обращается к программе. Каждая функция — команда из src-tauri/src/commands.rs.
// В обычном браузере (npm run dev без Tauri) вместо программы работает mock.ts.

import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { mockInvoke, mockListen } from "./mock";
import type { Bootstrap, DeviceCode, GameEvent, JobEvent, Library, Loader, LoaderChoice, Manifest, Profile, Settings } from "./types";

export const inApp = "__TAURI_INTERNALS__" in window;

const invoke = <T>(command: string, args?: Record<string, unknown>): Promise<T> =>
  inApp ? tauriInvoke<T>(command, args) : (mockInvoke(command, args ?? {}) as Promise<T>);

const subscribe = <T>(name: string, handler: (payload: T) => void) =>
  inApp ? listen<T>(name, (e) => handler(e.payload)) : mockListen(name, handler as (payload: unknown) => void);

export const api = {
  bootstrap: () => invoke<Bootstrap>("bootstrap"),
  refreshVersions: () => invoke<Manifest>("refresh_versions"),
  library: () => invoke<Library>("library"),
  loaderChoices: (versionId: string) => invoke<LoaderChoice[]>("loader_choices", { versionId }),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),

  play: (target: string) => invoke<{ gameId: number; disconnected: boolean }>("play", { target }),
  install: (target: string, repair: boolean) => invoke<void>("install", { target, repair }),
  cancelJob: (target: string) => invoke<void>("cancel_job", { target }),
  killGame: (gameId: number) => invoke<boolean>("kill_game", { gameId }),

  deleteVersion: (id: string, withWorlds: boolean) => invoke<void>("delete_version", { id, withWorlds }),
  createBuild: (name: string, versionId: string, loader: Loader | null) =>
    invoke<{ id: string }>("create_build", { name, versionId, loader }),
  updateBuild: (id: string, name: string, maxMemoryMb: number | null) =>
    invoke<void>("update_build", { id, name, maxMemoryMb }),
  deleteBuild: (id: string) => invoke<void>("delete_build", { id }),

  repairLauncher: () => invoke<{ checkedVersions: number; removedLeftovers: number }>("repair_launcher"),
  openFolder: (target: string | null) => invoke<void>("open_folder", { target }),
  pickDataDir: () => invoke<boolean>("pick_data_dir"),
  resetDataDir: () => invoke<void>("reset_data_dir"),
  pickJava: () => invoke<{ path: string; major: number } | null>("pick_java"),

  checkSession: () => invoke<Profile | null>("check_session"),
  loginWindow: () => invoke<{ profile: Profile; remembered: boolean }>("login_window"),
  loginStart: () => invoke<DeviceCode>("login_start"),
  loginOpenPage: () => invoke<void>("login_open_page"),
  loginWait: () => invoke<{ profile: Profile; remembered: boolean }>("login_wait"),
  loginCancel: () => invoke<void>("login_cancel"),
  logout: () => invoke<void>("logout"),

  onJob: (handler: (event: JobEvent) => void) => subscribe("job", handler),
  onGame: (handler: (event: GameEvent) => void) => subscribe("game", handler),
};

export const win = {
  minimize: () => inApp && getCurrentWindow().minimize(),
  toggleMaximize: () => inApp && getCurrentWindow().toggleMaximize(),
  close: () => inApp && getCurrentWindow().close(),
};
