// Моды, ресурспаки и шейдеры выбранной версии: что лежит в папке и что нашлось на сайте.

import { api } from "./api";
import type { App, Entry } from "./app.svelte";
import { errorText, toError } from "./errors";
import { t } from "./i18n.svelte";
import type { ContentItem, ContentKind, FoundProject, InstalledContent, ShaderMod } from "./types";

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
  shaderMod = $state.raw<ShaderMod | null>(null);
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
    });
    if (!actual()) return;
    this.items ??= [];
    // Без этих ответов сайта список и поиск всё равно полезны, поэтому о сбоях молчим.
    if (kind === "shaders") {
      const mod = await api.shaderMod(target).catch(() => null);
      if (actual()) this.shaderMod = mod;
    }
    if (!this.onSite) return;
    const have = await api.installedProjects(target, kind).catch(() => null);
    if (have && actual()) this.have = have;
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

  private key = (id: string) => `${this.target}/${id}`;

  /** Доля скачанного, `null` — сейчас не ставится. */
  progress(id: string): number | null {
    const job = this.app.jobs[this.key(id)];
    return job ? (job.totalBytes ? Math.min(1, job.doneBytes / job.totalBytes) : 0) : null;
  }

  async install(id: string, title: string, kind = this.kind) {
    const { target } = this;
    await this.app.runJob(this.key(id), "content", async () => {
      const result = await api.installContent(target, kind, id);
      if (target === this.target && kind === this.kind) this.have = [...this.have, id];
      this.report(title, result);
    });
    if (target === this.target) await this.reload();
  }

  /** Докачивает моды, без которых не работает этот. */
  async installNeeded(item: ContentItem) {
    const { target } = this;
    await this.app.runJob(this.key(item.file), "content", async () => this.report(item.name, await api.installNeeded(target, item.file)));
    if (target === this.target) await this.reload();
  }

  private report(title: string, { names, missing, disabled }: InstalledContent) {
    const texts = [];
    const lost = missing.join(", ");
    if (names.length > 1) texts.push(t().say.alsoInstalled(title, names.slice(1).join(", ")));
    if (missing.length) texts.push(disabled ? t().say.turnedOff(title, lost) : t().say.missing(title, lost));
    if (texts.length) this.app.say(texts.join(" "), missing.length > 0);
  }

  cancel(id: string) {
    void this.app.cancel(this.key(id));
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
