// Моды, ресурспаки и шейдеры выбранной версии: что лежит в папке и что нашлось на сайте.

import { api } from "./api";
import type { App, Entry } from "./app.svelte";
import { errorText, toError } from "./errors";
import { t } from "./i18n.svelte";
import type { ContentItem, ContentKind, FoundProject } from "./types";

/** Моды и шейдеры без загрузчика не работают, поэтому обычной версии остаются ресурспаки. */
export const contentKinds = (entry: Entry): ContentKind[] => (entry.build?.loader ? ["mods", "resourcepacks", "shaders"] : ["resourcepacks"]);

export class Content {
  kind = $state<ContentKind>("mods");
  /** Открыт поиск на сайте, а не список установленного. */
  onSite = $state(false);
  query = $state("");
  /** `null` — ещё читаем папку. */
  items = $state.raw<ContentItem[] | null>(null);
  found = $state.raw<FoundProject[]>([]);
  total = $state(0);
  searching = $state(false);
  failure = $state<string | null>(null);
  /** Id проектов сайта, которые уже стоят. */
  have = $state.raw<string[]>([]);
  /** Мод, без которого шейдеры не заработают. `null` — он есть или не нужен. */
  shaderMod = $state<string | null>(null);
  /** Файлы держат над окном. */
  dropping = $state(false);

  private target = "";
  private timer = 0;
  /** Растёт с каждым новым поиском: ответ на прежний запрос не должен затереть новый. */
  private turn = 0;

  constructor(private app: App) {}

  open(entry: Entry, kind = contentKinds(entry)[0]) {
    this.target = entry.target;
    this.app.screen = "content";
    this.query = "";
    this.items = null;
    this.show(kind, false);
  }

  show(kind: ContentKind, onSite: boolean, query = this.query) {
    if (kind !== this.kind) this.items = null;
    Object.assign(this, { kind, onSite, query, have: [], shaderMod: null });
    void this.reload();
    if (onSite) this.search(true);
    else this.turn++;
  }

  /** Перечитывает папку: файлы могли добавить и мимо лаунчера. */
  async reload() {
    const { target, kind } = this;
    const actual = () => target === this.target && kind === this.kind;
    await this.app.attempt(async () => {
      const items = await api.content(target, kind);
      if (actual()) this.items = items;
      if (kind === "shaders") {
        const mods = await api.content(target, "mods");
        if (actual()) this.shaderMod = mods.some((mod) => mod.enabled && /iris|oculus|optifine/i.test(mod.file)) ? null : this.shaderModName();
      }
    });
    if (!actual()) return;
    this.items ??= [];
    if (!this.onSite) return;
    // Без этого поиск всё равно полезен, поэтому о сбое молчим.
    const have = await api.installedProjects(target, kind).catch(() => null);
    if (have && actual()) this.have = have;
  }

  private shaderModName(): string | null {
    const build = this.app.current?.build;
    if (!build?.loader) return null;
    return build.loader.kind === "forge" || build.versionId === "1.20.1" && build.loader.kind === "neoforge" ? "Oculus" : "Iris";
  }

  /** Новый поиск. Пока печатают, ждём паузы. */
  search(now = false) {
    clearTimeout(this.timer);
    this.turn++;
    this.searching = true;
    this.failure = null;
    if (now) Object.assign(this, { found: [], total: 0 });
    this.timer = window.setTimeout(() => void this.load(0), now ? 0 : 350);
  }

  more() {
    if (!this.searching && !this.failure && this.found.length < this.total) void this.load(this.found.length);
  }

  private async load(offset: number) {
    const turn = this.turn;
    this.searching = true;
    this.failure = null;
    try {
      const page = await api.searchContent(this.target, this.kind, this.query, offset);
      if (turn !== this.turn) return;
      // Пока листают, список на сайте может сдвинуться и прислать то же самое ещё раз.
      const known = new Set(offset ? this.found.map((p) => p.id) : []);
      const fresh = page.found.filter((p) => !known.has(p.id));
      this.found = offset ? [...this.found, ...fresh] : fresh;
      this.total = page.found.length ? page.total : this.found.length;
    } catch (e) {
      if (turn === this.turn) this.failure = errorText(toError(e));
    } finally {
      if (turn === this.turn) this.searching = false;
    }
  }

  retry() {
    void this.load(this.found.length);
  }

  private key = (project: FoundProject) => `${this.target}/${project.id}`;

  /** Доля скачанного, `null` — сейчас не ставится. */
  progress(project: FoundProject): number | null {
    const job = this.app.jobs[this.key(project)];
    return job ? (job.totalBytes ? Math.min(1, job.doneBytes / job.totalBytes) : 0) : null;
  }

  async install(project: FoundProject) {
    const { target, kind } = this;
    await this.app.runJob(this.key(project), "content", async () => {
      const { names, missing } = await api.installContent(target, kind, project.id);
      if (target === this.target && kind === this.kind) this.have = [...this.have, project.id];
      const texts = [];
      if (names.length > 1) texts.push(t().say.alsoInstalled(project.title, names.slice(1).join(", ")));
      if (missing.length) texts.push(t().say.missing(project.title, missing.join(", ")));
      if (texts.length) this.app.say(texts.join(" "), missing.length > 0);
    });
    if (target === this.target && kind === this.kind) await this.reload();
  }

  cancel(project: FoundProject) {
    void this.app.cancel(this.key(project));
  }

  async enable(item: ContentItem) {
    // Сразу показываем новое состояние: если не выйдет, `reload` вернёт галочку на место.
    this.items = (this.items ?? []).map((other) => (other === item ? { ...item, enabled: !item.enabled } : other));
    await this.app.attempt(() => api.enableMod(this.target, item.file, !item.enabled));
    await this.reload();
  }

  async remove(item: ContentItem) {
    if (await this.app.attempt(() => api.removeContent(this.target, this.kind, item.file))) this.app.say(t().say.contentRemoved(item.name));
    await this.reload();
  }

  /** Файлы бросили в окно: они уходят в ту сборку, которая сейчас открыта. */
  async drop(paths: string[]) {
    const entry = this.app.current;
    if (!entry || !paths.length) return;
    await this.app.attempt(async () => {
      const { added, error } = await api.addContent(entry.target, paths);
      if (error) this.app.say(errorText(error), true);
      if (added.length && this.app.current?.target === entry.target) this.open(entry, added.includes(this.kind) ? this.kind : added[0]);
    });
  }

  openFolder() {
    void this.app.openFolder(this.target, this.kind);
  }
  openPage(project: FoundProject) {
    void this.app.attempt(() => api.openProject(this.kind, project.id));
  }
}
