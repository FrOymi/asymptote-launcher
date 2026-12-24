// Поиск на сайте с подгрузкой по страницам. Общий для содержимого сборки и готовых сборок.

import { errorText, toError } from "./errors";
import type { FoundProject } from "./types";

export class SiteSearch {
  found = $state.raw<FoundProject[]>([]);
  total = $state(0);
  searching = $state(false);
  failure = $state<string | null>(null);

  private timer = 0;
  /** Растёт с каждым новым поиском: ответ на прежний запрос не должен затереть новый. */
  private turn = 0;

  constructor(private ask: (offset: number) => Promise<{ found: FoundProject[]; total: number }>) {}

  /** Новый поиск. Пока печатают, ждём паузы. */
  start(now = false) {
    this.stop();
    this.searching = true;
    this.failure = null;
    if (now) Object.assign(this, { found: [], total: 0 });
    this.timer = window.setTimeout(() => void this.load(0), now ? 0 : 350);
  }

  stop() {
    clearTimeout(this.timer);
    this.turn++;
  }

  more() {
    if (!this.searching && !this.failure && this.found.length < this.total) void this.load(this.found.length);
  }

  retry() {
    void this.load(this.found.length);
  }

  private async load(offset: number) {
    const turn = this.turn;
    this.searching = true;
    this.failure = null;
    try {
      const page = await this.ask(offset);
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
}
