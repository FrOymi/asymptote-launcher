// Состояние интерфейса и действия над ним. Экраны читают `app` и вызывают его методы, сами с программой не общаются.

import { setLight, setTheme } from "../design/light";
import { setAnimations } from "../design/motion";
import type { Scene } from "../design/scene";
import { DEFAULT_THEME, type Theme } from "../design/themes";
import { api, win } from "./api";
import { Content } from "./content.svelte";
import { errorText, toError } from "./errors";
import { Packs } from "./packs.svelte";
import { setLanguage, t, type Language } from "./i18n.svelte";
import type {
  AppError, Bootstrap, Build, ContentKind, JobEvent, Loader, LoaderChoice, Manifest, Mode, Profile, Settings, Stage, VersionKind,
} from "./types";

const LOG_LIMIT = 3000;
/** Пока ждём подтверждения входа, лампа горит вполнакала. */
const WARMING_UP = 0.15;

export type Screen = "home" | "content" | "add" | "settings";

export interface Job {
  kind: "play" | "install" | "repair" | "content" | "update";
  stage: Stage;
  doneBytes: number;
  totalBytes: number;
  /** Доля всей работы. Только растёт: этап может качать в несколько заходов. */
  progress: number;
  /** Доля файлов: у части этапов размер заранее неизвестен. */
  files: number;
  /** Байт в секунду. */
  speed: number;
  /** Программа взялась за загрузку. Пока `false`, она может ждать своей очереди: версии ставятся по одной. */
  started: boolean;
  /** Сначала качается содержимое готовой сборки, потом сама игра. */
  pack: boolean;
  cancelling: boolean;
}

/** Строка списка слева: сборка или обычная версия. */
export interface Entry {
  target: string;
  versionId: string;
  title: string;
  build: Build | null;
  installed: boolean;
  kind: VersionKind | null;
}

/** Доля каждого этапа в общей полосе: иначе полоса трижды начиналась бы с нуля. */
const STAGES: Record<Stage, [from: number, to: number]> = {
  resolvingVersion: [0, 0.02],
  modpack: [0.04, 1], // доля от PACK_SHARE
  coreFiles: [0.02, 0.3],
  assets: [0.3, 0.75],
  natives: [0.75, 0.76],
  javaRuntime: [0.76, 0.92],
  modLoader: [0.92, 1],
  done: [1, 1],
};

/** Какую часть общей полосы занимает содержимое готовой сборки. */
const PACK_SHARE = 0.5;

export const LAUNCHER_JOB = "launcher";
export const UPDATE_JOB = "update";

export class App {
  ready = $state(false);
  screen = $state<Screen>("home");
  /** Вкладка в «Добавить версию» */
  addTab = $state<"versions" | "packs">("versions");
  settings = $state<Settings>(null!);
  info = $state<Omit<Bootstrap, "settings" | "library" | "manifest" | "account" | "running">>(null!);
  manifest = $state.raw<Manifest | null>(null);
  manifestFailed = $state(false);
  installed = $state.raw<string[]>([]);
  builds = $state.raw<Build[]>([]);
  account = $state.raw<Profile | null>(null);

  jobs = $state<Record<string, Job>>({});
  /** target → id игры */
  running = $state<Record<string, number>>({});
  /** Игры, которые запущены, но своего окна ещё не показали. */
  starting = $state<Record<string, true>>({});
  /** target → код выхода упавшей игры */
  crashed = $state<Record<string, number | null>>({});
  logs = $state.raw<Record<string, { text: string; error: boolean }[]>>({});

  toast = $state<{ text: string; error: boolean } | null>(null);
  loginOpen = $state(false);
  /** Вход начат, чтобы играть онлайн (переключателем), а не просто добавить аккаунт в настройках. */
  loginGoesOnline = $state(false);
  /** Вход понадобился сам, без нажатия: сначала объясняем зачем и только потом открываем окно Microsoft. */
  loginExpired = $state(false);

  /** Номер вышедшей версии лаунчера */
  update = $state<string | null>(null);
  updateOpen = $state(false);

  readonly content = new Content(this);
  readonly packs = new Packs(this);
  scene: Scene | null = null;
  private loaders: Record<string, LoaderChoice[]> = {};
  private toastTimer = 0;
  private saveTimer = 0;
  private saving: Promise<unknown> = Promise.resolve();
  private pendingLogs: Record<string, { text: string; error: boolean }[]> = {};
  private logTimer = 0;
  private speedMark: Record<string, { at: number; bytes: number }> = {};

  // ---- список и выбор ----

  private kinds = $derived(new Map(this.manifest?.versions.map((v) => [v.id, v.type]) ?? []));

  private versionEntry(id: string): Entry {
    return {
      target: `v:${id}`,
      versionId: id,
      title: id,
      build: null,
      installed: this.installed.includes(id),
      kind: this.kinds.get(id) ?? null,
    };
  }

  buildEntries: Entry[] = $derived(
    this.builds.map((build) => ({
      target: `b:${build.id}`,
      versionId: build.versionId,
      title: build.name,
      build,
      installed: build.installed,
      kind: this.kinds.get(build.versionId) ?? null,
    })),
  );

  /** Установленные версии, новые сверху, плюс те, что сейчас ставятся или выбраны. */
  versionEntries: Entry[] = $derived.by(() => {
    const ids = new Set(this.installed);
    for (const target of [...Object.keys(this.jobs), this.settings?.lastTarget ?? ""]) {
      // С чертой — установка мода в эту версию, а не сама версия.
      if (target.startsWith("v:") && !target.includes("/")) ids.add(target.slice(2));
    }
    // Самый первый запуск: сразу предлагаем последнюю версию, чтобы играть можно было в одно нажатие.
    if (!ids.size && !this.builds.length && this.manifest) ids.add(this.manifest.latest.release);
    const order = new Map(this.manifest?.versions.map((v, i) => [v.id, i]) ?? []);
    return [...ids].sort((a, b) => (order.get(a) ?? 1e9) - (order.get(b) ?? 1e9)).map((id) => this.versionEntry(id));
  });

  current: Entry | null = $derived.by(() => {
    const all = [...this.buildEntries, ...this.versionEntries];
    return all.find((e) => e.target === this.settings?.lastTarget) ?? all[0] ?? null;
  });

  select(target: string) {
    this.settings.lastTarget = target;
    this.screen = "home";
    this.save();
  }

  private progress(job: Job): number {
    const [from, to] = STAGES[job.stage];
    const part = job.totalBytes > 0 ? Math.min(1, job.doneBytes / job.totalBytes) : job.files;
    if (job.kind === "update") return part;
    const share = from + (to - from) * part;
    if (job.stage === "modpack") return share * PACK_SHARE;
    return job.pack ? PACK_SHARE + share * (1 - PACK_SHARE) : share;
  }

  // ---- старт ----

  async start() {
    const data = await api.bootstrap();
    this.fill(data);
    setTheme(this.theme);
    setLight(this.settings.mode === "online" ? 1 : 0, true);
    await Promise.all([api.onJob((e) => this.onJob(e)), api.onGame((e) => this.onGame(e))]);
    void win.onDrop(
      (inside) => (this.content.dropping = inside && this.takesFiles),
      (paths) => this.takesFiles && void this.content.drop(paths),
    );
    this.ready = true;
    void this.refreshManifest();
    if (this.settings.mode === "online") void this.checkSession();
    void this.checkUpdate();
  }

  /** Брошенные файлы принимает открытая версия; поверх окон и настроек непонятно, куда они попадут. */
  private get takesFiles() {
    return (this.screen === "home" || this.screen === "content") && !!this.current && !document.querySelector("dialog[open]");
  }

  /** Обновляет вход в фоне. О сбоях связи молчим: играть можно и без неё. */
  private async checkSession() {
    try {
      this.account = (await api.checkSession()) ?? this.account;
    } catch (e) {
      const error = toError(e);
      if (error.kind !== "auth_session_expired" || this.settings.mode !== "online" || this.loginOpen) return;
      this.openLogin(true, true);
    }
  }

  private fill({ settings, library, manifest, account, running, ...info }: Bootstrap) {
    this.settings = settings;
    this.installed = library.installed;
    this.builds = library.builds;
    this.manifest = manifest ?? this.manifest;
    this.account = account;
    this.running = Object.fromEntries(running.map((g) => [g.target, g.gameId]));
    this.info = info;
    setLanguage(settings.language ?? info.systemLanguage);
  }

  async refreshManifest() {
    this.manifestFailed = false;
    try {
      this.manifest = await api.refreshVersions();
    } catch {
      this.manifestFailed = true; // остаётся сохранённый список, если он был
    }
  }

  private async refreshLibrary() {
    const library = await api.library();
    this.installed = library.installed;
    this.builds = library.builds;
  }

  // ---- обновление лаунчера ----

  /** Ищет новую версию в фоне. О сбоях молчим: в следующий раз проверим снова. */
  private async checkUpdate() {
    this.update = await api.checkUpdate().catch(() => null);
    // Человек мог уже начать играть: тогда не мешаем, в настройках кнопка всё равно есть.
    if (this.update && this.settings.updateReminders && !this.busy) this.updateOpen = true;
  }

  /** Идёт загрузка или игра. */
  get busy() {
    return Object.keys(this.jobs).length > 0 || Object.keys(this.running).length > 0;
  }

  async installUpdate() {
    await this.saveNow();
    // Когда всё удалось, лаунчер закрывается, и сюда выполнение уже не возвращается.
    if (!(await this.runJob(UPDATE_JOB, "update", () => api.installUpdate()))) this.updateOpen = false;
  }

  /** `silent` — больше не предлагать при запуске. */
  async declineUpdate(silent: boolean) {
    this.updateOpen = false;
    if (!silent) return;
    this.settings.updateReminders = false;
    await this.saveNow();
  }

  // ---- настройки ----

  /** Сохраняет с небольшой задержкой: ползунки и ввод меняют настройки много раз подряд. */
  save() {
    clearTimeout(this.saveTimer);
    this.saveTimer = window.setTimeout(() => void this.saveNow(), 250);
  }

  /** Сохраняет сразу. Записи идут строго друг за другом: иначе старая могла бы затереть новую. */
  saveNow() {
    clearTimeout(this.saveTimer);
    return (this.saving = this.saving.then(() => this.attempt(() => api.saveSettings($state.snapshot(this.settings)))));
  }

  get theme(): Theme {
    return this.settings?.theme ?? DEFAULT_THEME;
  }

  setTheme(theme: Theme) {
    this.settings.theme = theme;
    setTheme($state.snapshot(theme));
    this.save();
  }

  applyAnimations() {
    setAnimations(this.settings.animations);
    this.save();
  }

  setLanguage(language: Language) {
    this.settings.language = language;
    setLanguage(language);
    this.save();
  }

  /** Показать цвета другого режима, не переключая сам режим (настройка цветов). */
  previewLight(mode: Mode) {
    setLight(mode === "online" ? 1 : 0);
  }

  // ---- режимы и аккаунт ----

  async switchMode() {
    if (this.settings.mode === "online") return this.applyMode("offline");
    if (this.account) return this.applyMode("online");
    this.openLogin(true);
  }

  private async applyMode(mode: Mode) {
    this.settings.mode = mode;
    setLight(mode === "online" ? 1 : 0);
    await this.saveNow();
  }

  /** `goOnline` — после входа сразу включить онлайн. Из настроек режим остаётся прежним. */
  openLogin(goOnline: boolean, expired = false) {
    this.loginOpen = true;
    this.loginExpired = expired;
    this.loginGoesOnline = goOnline;
    if (goOnline && this.settings.mode === "offline") setLight(WARMING_UP);
  }

  closeLogin() {
    this.loginOpen = false;
    setLight(this.settings.mode === "online" ? 1 : 0);
  }

  async loggedIn(profile: Profile, remembered: boolean) {
    this.account = profile;
    if (this.loginGoesOnline) this.settings.mode = "online";
    this.closeLogin();
    let text = t().say.signedIn(profile.name);
    if (!remembered) text += ` ${t().say.notRemembered}`;
    if (this.settings.mode === "offline") text += ` ${t().say.howToGoOnline}`;
    this.say(text);
    await this.saveNow();
  }

  async logout() {
    if (!(await this.attempt(() => api.logout()))) return;
    this.account = null;
    this.settings.mode = "offline";
    setLight(0);
    this.say(t().say.signedOut);
  }

  // ---- игра и загрузки ----

  async play(entry: Entry) {
    const { target } = entry;
    delete this.crashed[target];
    await this.saveNow(); // программа берёт ник и память из сохранённых настроек
    if (entry.installed) this.scene?.rush();
    await this.runJob(target, "play", async () => {
      const { disconnected } = await api.play(target);
      this.settings.lastPlayed[target] = Math.floor(Date.now() / 1000);
      if (disconnected) this.say(t().say.disconnected);
    });
  }

  async install(target: string) {
    await this.runJob(target, "install", () => api.install(target, false));
  }

  async repair(entry: Entry) {
    const done = await this.runJob(entry.target, "repair", () => api.install(entry.target, true));
    if (done) {
      delete this.crashed[entry.target];
      this.say(t().say.repaired(entry.title));
    }
  }

  async repairLauncher() {
    let checked = 0;
    const done = await this.runJob(LAUNCHER_JOB, "repair", async () => {
      checked = (await api.repairLauncher()).checkedVersions;
    });
    if (done) this.say(checked ? t().say.launcherRepaired : t().say.launcherCleaned);
  }

  async cancel(target: string) {
    const job = this.jobs[target];
    if (!job) return;
    job.cancelling = true;
    await api.cancelJob(target);
  }

  async stop(target: string) {
    const gameId = this.running[target];
    if (gameId !== undefined) await api.killGame(gameId);
  }

  async runJob(target: string, kind: Job["kind"], work: () => Promise<void>): Promise<boolean> {
    if (this.jobs[target]) return false;
    this.jobs[target] = { kind, stage: "resolvingVersion", doneBytes: 0, totalBytes: 0, files: 0, speed: 0, started: false, progress: 0, pack: false, cancelling: false };
    const done = await this.attempt(work);
    delete this.jobs[target];
    delete this.speedMark[target];
    await this.attempt(() => this.refreshLibrary());
    return done;
  }

  private onJob(event: JobEvent) {
    const job = this.jobs[event.target];
    if (!job) return;
    job.started = true;
    if (event.event === "stage") {
      if (event.stage === "modpack") job.pack = true;
      Object.assign(job, { stage: event.stage, doneBytes: 0, totalBytes: 0, files: 0 });
      delete this.speedMark[event.target];
      job.progress = Math.max(job.progress, this.progress(job));
      return;
    }
    job.doneBytes = event.doneBytes;
    job.totalBytes = event.totalBytes;
    job.files = event.totalFiles ? event.doneFiles / event.totalFiles : 0;
    job.progress = Math.max(job.progress, this.progress(job));
    const now = performance.now();
    const mark = this.speedMark[event.target];
    if (!mark) this.speedMark[event.target] = { at: now, bytes: event.doneBytes };
    else if (now - mark.at > 700) {
      job.speed = Math.max(0, ((event.doneBytes - mark.bytes) / (now - mark.at)) * 1000);
      this.speedMark[event.target] = { at: now, bytes: event.doneBytes };
    }
  }

  private onGame(event: Parameters<Parameters<typeof api.onGame>[0]>[0]) {
    const { target } = event;
    if (event.event === "started") {
      this.running[target] = event.gameId;
      this.starting[target] = true;
      this.logs = { ...this.logs, [target]: [] };
    } else if (event.event === "windowShown") {
      delete this.starting[target];
    } else if (event.event === "log") {
      (this.pendingLogs[target] ??= []).push({ text: event.line, error: event.stream === "stderr" });
      // Игра печатает сотни строк в секунду: показываем их пачками.
      this.logTimer ||= window.setTimeout(() => this.flushLogs(), 200);
    } else {
      delete this.running[target];
      delete this.starting[target];
      this.flushLogs();
      if (!event.killed && event.exitCode !== 0) this.crashed[target] = event.exitCode;
    }
  }

  private flushLogs() {
    clearTimeout(this.logTimer);
    this.logTimer = 0;
    const logs = { ...this.logs };
    for (const [target, lines] of Object.entries(this.pendingLogs)) {
      logs[target] = [...(logs[target] ?? []), ...lines].slice(-LOG_LIMIT);
    }
    this.pendingLogs = {};
    this.logs = logs;
  }

  // ---- сборки и удаление ----

  /** Загрузчики модов для версии игры. Полный ответ запоминаем, неполный в следующий раз спросим снова. */
  async loaderChoices(versionId: string): Promise<LoaderChoice[]> {
    const known = this.loaders[versionId];
    if (known) return known;
    const choices = await api.loaderChoices(versionId);
    if (choices.every((c) => c.versions.length)) this.loaders[versionId] = choices;
    return choices;
  }

  /** Добавляет версию или, если задано имя, новую сборку, и начинает загрузку. */
  async add(versionId: string, name: string, loader: Loader | null) {
    if (name.trim()) await this.addBuild(() => api.createBuild(name, versionId, loader));
    else await this.open(`v:${versionId}`);
  }

  async addBuild(create: () => Promise<{ id: string }>) {
    let target = "";
    const created = await this.attempt(async () => {
      target = `b:${(await create()).id}`;
      await this.refreshLibrary();
    });
    if (created) await this.open(target);
  }

  /** Показывает версию или сборку и докачивает её, если нужно. */
  private async open(target: string) {
    this.select(target);
    if (!this.current?.installed) await this.install(target);
  }

  async updateBuild(id: string, name: string, maxMemoryMb: number | null) {
    return this.attempt(async () => {
      await api.updateBuild(id, name, maxMemoryMb);
      await this.refreshLibrary();
    });
  }

  async remove(entry: Entry, withWorlds: boolean) {
    const done = await this.attempt(async () => {
      if (entry.build) await api.deleteBuild(entry.build.id);
      else await api.deleteVersion(entry.versionId, withWorlds);
      if (this.settings.lastTarget === entry.target) this.settings.lastTarget = null;
      await this.refreshLibrary();
    });
    if (done) {
      this.save();
      this.say(entry.build ? t().say.buildRemoved(entry.title) : t().say.versionRemoved(entry.title));
    }
    return done;
  }

  // ---- папки ----

  async openFolder(target: string | null, kind: ContentKind | null = null) {
    await this.attempt(() => api.openFolder(target, kind));
  }

  async changeDataDir(reset: boolean) {
    await this.saveNow();
    await this.attempt(async () => {
      if (reset) await api.resetDataDir();
      else if (!(await api.pickDataDir())) return;
      this.manifest = null;
      this.fill(await api.bootstrap());
      this.say(t().say.folderChanged);
      void this.refreshManifest();
    });
  }

  async pickJava() {
    await this.attempt(async () => {
      const java = await api.pickJava();
      if (!java) return;
      this.settings.javaPath = java.path;
      this.save();
      this.say(t().say.javaChosen(java.major));
    });
  }

  // ---- сообщения ----

  say(text: string, error = false) {
    this.toast = { text, error };
    clearTimeout(this.toastTimer);
    this.toastTimer = window.setTimeout(() => (this.toast = null), error ? 9000 : 4500);
  }

  /** Выполняет действие; ошибку показывает пользователю. Отмена — не ошибка. */
  async attempt(work: () => Promise<unknown>): Promise<boolean> {
    try {
      await work();
      return true;
    } catch (e) {
      const error: AppError = toError(e);
      if (error.kind === "cancelled") return false;
      console.error(error.kind, error.message);
      if (error.kind === "auth_session_expired" && this.settings.mode === "online") {
        this.openLogin(true, true);
        return false;
      }
      this.say(errorText(error), true);
      return false;
    }
  }
}

export const app = new App();
