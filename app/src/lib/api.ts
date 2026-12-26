// Единственное место, где интерфейс обращается к программе. Каждая функция — команда из src-tauri/src/commands.rs.
// В обычном браузере (npm run dev без Tauri) вместо программы работает mock.ts.

import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type {
  AppError, Bootstrap, ContentItem, ContentKind, DeviceCode, FoundProject, GameEvent, InstalledContent, JobEvent, Library, Loader, LoaderChoice, Manifest, PackVersion, Profile, Settings, ShaderMod,
} from "./types";

export const inApp = "__TAURI_INTERNALS__" in window;
// В готовый лаунчер имитация не попадает
const mock = import.meta.env.MODE === "production" ? null : import("./mock");

const invoke = <T>(command: string, args?: Record<string, unknown>): Promise<T> =>
  inApp || !mock ? tauriInvoke<T>(command, args) : (mock.then((m) => m.mockInvoke(command, args ?? {})) as Promise<T>);

const subscribe = <T>(name: string, handler: (payload: T) => void) =>
  inApp || !mock ? listen<T>(name, (e) => handler(e.payload)) : mock.then((m) => m.mockListen(name, handler as (payload: unknown) => void));

export const api = {
  bootstrap: () => invoke<Bootstrap>("bootstrap"),
  refreshVersions: () => invoke<Manifest>("refresh_versions"),
  library: () => invoke<Library>("library"),
  /** Номер новой версии лаунчера */
  checkUpdate: () => invoke<string | null>("check_update"),
  installUpdate: () => invoke<void>("install_update"),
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

  content: (target: string, kind: ContentKind) => invoke<ContentItem[]>("content", { target, kind }),
  addContent: (target: string, paths: string[]) => invoke<{ added: ContentKind[]; error: AppError | null }>("add_content", { target, paths }),
  enableMod: (target: string, file: string, enabled: boolean) => invoke<void>("enable_mod", { target, file, enabled }),
  removeContent: (target: string, kind: ContentKind, file: string) => invoke<void>("remove_content", { target, kind, file }),
  searchContent: (target: string, kind: ContentKind, query: string, offset: number) =>
    invoke<{ found: FoundProject[]; total: number }>("search_content", { target, kind, query, offset }),
  installedProjects: (target: string, kind: ContentKind) => invoke<string[]>("installed_projects", { target, kind }),
  installContent: (target: string, kind: ContentKind, project: string) =>
    invoke<InstalledContent>("install_content", { target, kind, project }),
  installNeeded: (target: string, file: string) => invoke<InstalledContent>("install_needed", { target, file }),
  shaderMod: (target: string) => invoke<ShaderMod | null>("shader_mod", { target }),
  openProject: (kind: ContentKind, project: string) => invoke<void>("open_project", { kind, project }),

  searchPacks: (query: string, gameVersion: string | null, offset: number) =>
    invoke<{ found: FoundProject[]; total: number }>("search_packs", { query, gameVersion, offset }),
  packVersions: (project: string) => invoke<PackVersion[]>("pack_versions", { project }),
  createPack: (version: string, name: string) => invoke<{ id: string }>("create_pack", { version, name }),
  openPack: (project: string) => invoke<void>("open_pack", { project }),

  repairLauncher: () => invoke<{ checkedVersions: number; removedLeftovers: number }>("repair_launcher"),
  openFolder: (target: string | null, kind: ContentKind | null) => invoke<void>("open_folder", { target, kind }),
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
  /** Файлы тащат над окном (`over`) и бросают в него. */
  onDrop: (over: (inside: boolean) => void, drop: (paths: string[]) => void) =>
    inApp &&
    getCurrentWindow().onDragDropEvent(({ payload }) => {
      if (payload.type === "enter") over(payload.paths.length > 0);
      else if (payload.type !== "over") over(false);
      if (payload.type === "drop") drop(payload.paths);
    }),
  close: () => inApp && getCurrentWindow().close(),
};
