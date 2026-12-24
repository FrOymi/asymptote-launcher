// Поддельная программа для браузера: позволяет менять дизайн без Rust и без скачивания игры.
// Ведёт себя как настоящая (загрузка идёт, игра запускается, вход проходит), но ничего не сохраняет.

import type { Bootstrap, Build, GameEvent, JobEvent, LoaderChoice, Manifest, Settings, Stage, VersionKind } from "./types";

type Handler = (payload: unknown) => void;
const handlers: Record<string, Set<Handler>> = { job: new Set(), game: new Set() };
const emit = (name: string, payload: JobEvent | GameEvent) => handlers[name].forEach((h) => h(payload));
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const fail = (kind: string) => Promise.reject({ kind, message: `mock: ${kind}` });

const RELEASES: [string, string][] = [
  ["26.1", "2026-03-24"], ["1.21.11", "2025-12-09"], ["1.21.10", "2025-10-07"], ["1.21.8", "2025-07-17"], ["1.21.5", "2025-03-25"],
  ["1.21.4", "2024-12-03"], ["1.21.1", "2024-08-08"], ["1.21", "2024-06-13"], ["1.20.6", "2024-04-29"], ["1.20.4", "2023-12-07"],
  ["1.20.1", "2023-06-12"], ["1.19.4", "2023-03-14"], ["1.19.2", "2022-08-05"], ["1.18.2", "2022-02-28"], ["1.17.1", "2021-07-06"],
  ["1.16.5", "2021-01-15"], ["1.15.2", "2020-01-21"], ["1.14.4", "2019-07-19"], ["1.13.2", "2018-10-22"], ["1.12.2", "2017-09-18"],
  ["1.11.2", "2016-12-21"], ["1.10.2", "2016-06-23"], ["1.9.4", "2016-05-10"], ["1.8.9", "2015-12-09"], ["1.7.10", "2014-06-26"],
  ["1.6.4", "2013-09-19"], ["1.5.2", "2013-05-02"], ["1.4.7", "2012-12-28"], ["1.3.2", "2012-08-16"], ["1.2.5", "2012-04-04"],
  ["1.1", "2012-01-12"], ["1.0", "2011-11-18"],
];
const entry = (id: string, type: VersionKind, day: string) => ({ id, type, releaseTime: `${day}T12:00:00+00:00` });

function makeManifest(): Manifest {
  const versions = RELEASES.map(([id, day]) => entry(id, "release", day));
  for (let year = 13; year <= 26; year++) {
    for (let week = 2; week <= 50; week += 3) {
      if (year === 26 && week > 10) break;
      const day = new Date(Date.UTC(2000 + year, 0, week * 7)).toISOString().slice(0, 10);
      versions.push(entry(`${year}w${String(week).padStart(2, "0")}a`, "snapshot", day));
    }
  }
  for (let i = 9; i >= 0; i--) versions.push(entry(i > 7 ? `b1.${i}.1` : `b1.${i}`, "old_beta", `2011-0${Math.max(1, i)}-10`));
  for (let i = 6; i >= 0; i--) versions.push(entry(`a1.2.${i}`, "old_alpha", `2010-1${i > 3 ? 1 : 0}-0${i + 1}`));
  versions.sort((a, b) => b.releaseTime.localeCompare(a.releaseTime));
  return { latest: { release: "26.1", snapshot: "26w08a" }, versions };
}

const now = Math.floor(Date.now() / 1000);
let settings: Settings = {
  language: null,
  mode: "offline", nick: "Fr0ymi", lastTarget: "v:1.21.11", lastPlayed: { "v:1.21.11": now - 90_000, "b:tehno": now - 400_000 },
  filter: { release: true, snapshot: false, oldBeta: false, oldAlpha: false }, maxMemoryMb: null,
  resolution: null, javaPath: null, jvmArgs: "", afterLaunch: "hide", animations: true, introAnimation: true, theme: null, dataDir: null,
};
let installed = ["1.21.11", "1.12.2", "1.7.10"];
let builds: Build[] = [
  { id: "tehno", name: "Технологии и поезда", versionId: "1.12.2", loader: { kind: "forge", version: "14.23.5.2859" }, maxMemoryMb: 6144, createdAt: now - 900_000, installed: true },
  { id: "s-druzyami", name: "С друзьями", versionId: "1.21.11", loader: null, maxMemoryMb: null, createdAt: now - 500_000, installed: true },
];
let account: Bootstrap["account"] = null;
let games: { gameId: number; target: string }[] = [];
let nextGame = 1;
const cancelled = new Set<string>();

const versionOf = (target: string) => (target.startsWith("v:") ? target.slice(2) : (builds.find((b) => b.id === target.slice(2))?.versionId ?? ""));

async function download(target: string, repair: boolean) {
  const id = versionOf(target);
  const build = builds.find((b) => `b:${b.id}` === target);
  if ((build ? build.installed : installed.includes(id)) && !repair) return;
  cancelled.delete(target);
  const stages: [Stage, number, number][] = [["coreFiles", 64, 74e6], ["assets", 3860, 412e6], ["javaRuntime", 310, 128e6]];
  if (build?.loader) stages.push(["modLoader", 6, 0]);
  emit("job", { target, event: "stage", stage: "resolvingVersion" });
  await sleep(300);
  for (const [stage, totalFiles, totalBytes] of stages) {
    emit("job", { target, event: "stage", stage });
    const steps = repair ? 10 : 28;
    for (let i = 1; i <= steps; i++) {
      await sleep(80);
      if (cancelled.has(target)) return fail("cancelled");
      const part = i / steps;
      emit("job", { target, event: "download", doneFiles: Math.round(totalFiles * part), totalFiles, doneBytes: totalBytes * part, totalBytes });
    }
  }
  if (build) build.installed = true;
  else if (!installed.includes(id)) installed = [...installed, id].sort();
}

function exit(gameId: number, exitCode: number | null, killed: boolean) {
  const game = games.find((g) => g.gameId === gameId);
  if (!game) return false;
  games = games.filter((g) => g !== game);
  emit("game", { target: game.target, gameId, event: "exited", exitCode, killed });
  return true;
}

async function play(target: string) {
  await download(target, false);
  await sleep(500);
  const gameId = nextGame++;
  games.push({ gameId, target });
  settings.lastPlayed[target] = Math.floor(Date.now() / 1000);
  emit("game", { target, gameId, event: "started", pid: 4242, version: versionOf(target) });
  const say = (line: string, stream: "stdout" | "stderr" = "stdout") => emit("game", { target, gameId, event: "log", stream, line });
  say(`[INFO] [Render thread] Setting user: ${settings.mode === "online" ? account?.name : settings.nick}`);
  say("[INFO] [Render thread] Backend library: LWJGL version 3.3.3");
  say("[INFO] [Render thread] Sound engine started");
  // 1.7.10 в демонстрации падает нарочно: видно, как лаунчер сообщает об ошибке
  if (versionOf(target) === "1.7.10") {
    setTimeout(() => {
      say("java.lang.IllegalStateException: demo crash", "stderr");
      say("\tat net.minecraft.client.main.Main.main(SourceFile:148)", "stderr");
      exit(gameId, 1, false);
    }, 1500);
  }
  else setTimeout(() => games.some((g) => g.gameId === gameId) && emit("game", { target, gameId, event: "windowShown" }), 3000);
  return { gameId, disconnected: false };
}

/** Fabric появился в 1.14, Forge в 1.6, NeoForge в 1.20.1; Quilt для 1.14.4 «не отвечает», чтобы было видно и такое. */
function loaderChoices(id: string): LoaderChoice[] {
  const [major, minor = 0, patch = 0] = id.split(".").map(Number);
  if (Number.isNaN(major)) return [];
  const since = (m: number, p = 0) => major > 1 || minor > m || (minor === m && patch >= p);
  const list = (kind: LoaderChoice["kind"], versions: string[], recommended = versions[0]): LoaderChoice => ({ kind, versions, recommended });
  return [
    ...(since(14) ? [list("fabric", ["0.19.2", "0.19.1", "0.18.4", "0.17.3"])] : []),
    ...(since(14) ? [id === "1.14.4" ? { kind: "quilt" as const, versions: [], recommended: null } : list("quilt", ["0.30.0-beta.2", "0.29.1"], "0.29.1")] : []),
    ...(since(6) ? [list("forge", [`47.4.32-${id}`, "47.4.10", "47.3.0"], "47.4.10")] : []),
    ...(since(20, 1) ? [list("neoforge", Array.from({ length: 60 }, (_, i) => `21.1.${230 - i}`))] : []),
  ];
}

let loginAborted = false;

const commands: Record<string, (args: any) => unknown> = {
  bootstrap: async (): Promise<Bootstrap> => ({
    settings, library: { installed, builds }, manifest: makeManifest(), account, running: games,
    dataDir: settings.dataDir ?? "C:\\Users\\Froymi\\AppData\\Local\\AsymptoteLauncher", nonAsciiPath: false, microsoftReady: true,
    totalMemoryMb: 16384, recommendedMemoryMb: 4096, os: "windows", systemLanguage: navigator.language.startsWith("ru") ? "ru" : "en", appVersion: "0.10.0",
  }),
  refresh_versions: () => makeManifest(),
  loader_choices: async (a): Promise<LoaderChoice[]> => {
    await sleep(500);
    return loaderChoices(a.versionId);
  },
  library: () => ({ installed, builds }),
  save_settings: (a) => void (settings = { ...a.settings, lastPlayed: settings.lastPlayed }),
  play: (a) => play(a.target),
  install: (a) => download(a.target, a.repair),
  cancel_job: (a) => void cancelled.add(a.target),
  kill_game: (a) => exit(a.gameId, null, true),
  delete_version: (a) => void (installed = installed.filter((id) => id !== a.id)),
  create_build: (a) => {
    const build = { id: `build-${Date.now()}`, name: a.name, versionId: a.versionId, loader: a.loader, maxMemoryMb: null, createdAt: Date.now() / 1000, installed: !a.loader && installed.includes(a.versionId) };
    builds = [...builds, build];
    return build;
  },
  update_build: (a) => {
    builds = builds.map((b) => (b.id === a.id ? { ...b, name: a.name, maxMemoryMb: a.maxMemoryMb } : b));
    return builds.find((b) => b.id === a.id);
  },
  delete_build: (a) => void (builds = builds.filter((b) => b.id !== a.id)),
  repair_launcher: async () => {
    for (let i = 0; i < installed.length; i++) await download("launcher", true);
    return { checkedVersions: installed.length, removedLeftovers: 2 };
  },
  open_folder: () => undefined,
  pick_data_dir: () => ((settings.dataDir = "D:\\Games\\Asymptote"), true),
  reset_data_dir: () => void (settings.dataDir = null),
  pick_java: () => ({ path: "C:\\Program Files\\Java\\jdk-21\\bin\\java.exe", major: 21 }),
  check_session: () => account,
  login_start: () => ((loginAborted = false), { userCode: "HJ4K-9QLT", verificationUri: "https://www.microsoft.com/link", expiresIn: 900 }),
  login_open_page: () => undefined,
  login_window: () => ((loginAborted = false), commands.login_wait({})),
  login_wait: async () => {
    for (let i = 0; i < 30; i++) {
      await sleep(120);
      if (loginAborted) return fail("cancelled");
    }
    account = { uuid: "0", name: "DemoPlayer" };
    return { profile: account, remembered: true };
  },
  login_cancel: () => void (loginAborted = true),
  logout: () => ((account = null), void (settings.mode = "offline")),
};

// JSON-копия, как при настоящей передаче: иначе интерфейс и «программа» делили бы одни объекты.
export async function mockInvoke(command: string, args: Record<string, unknown>): Promise<unknown> {
  const result = await commands[command](JSON.parse(JSON.stringify(args)));
  return result === undefined ? undefined : JSON.parse(JSON.stringify(result));
}

export async function mockListen(name: string, handler: Handler): Promise<() => void> {
  handlers[name].add(handler);
  return () => handlers[name].delete(handler);
}
