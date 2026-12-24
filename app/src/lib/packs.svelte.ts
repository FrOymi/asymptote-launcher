// Готовые сборки с сайта: поиск и версии выбранной.

import { api } from "./api";
import type { App } from "./app.svelte";
import { SiteSearch } from "./search.svelte";
import type { FoundProject, PackVersion } from "./types";

export class Packs {
  query = $state("");
  /** Пусто — для любой версии игры. */
  gameVersion = $state("");
  chosen = $state.raw<FoundProject | null>(null);
  /** `null` — ещё спрашиваем сайт. */
  versions = $state.raw<PackVersion[] | null>(null);
  failed = $state(false);
  readonly site = new SiteSearch((offset) => api.searchPacks(this.query, this.gameVersion || null, offset));

  constructor(private app: App) {}

  async choose(pack: FoundProject) {
    this.chosen = pack;
    this.versions = null;
    this.failed = false;
    const versions = await api.packVersions(pack.id).catch(() => null);
    if (this.chosen !== pack) return;
    this.versions = versions ?? [];
    this.failed = !versions;
  }

  /** Создаёт сборку и начинает загрузку. */
  add(version: string, name: string) {
    return this.app.addBuild(() => api.createPack(version, name));
  }

  openPage(pack: FoundProject) {
    void this.app.attempt(() => api.openPack(pack.id));
  }
}
