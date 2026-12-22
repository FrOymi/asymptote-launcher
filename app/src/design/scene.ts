// Космос и асимптота: фон окна, заставка и индикатор загрузки — одна сцена на canvas.
//
// Две ветви гиперболы y = ±(gap/2 + K/(x − x0)). Одна падает сверху, другая поднимается снизу, обе поворачивают
// вправо, к далёкой звезде, и сближаются, но не касаются. Ощущение бесконечного сближения дают сетка, которая
// увеличивается из точки схода (каждое удвоение незаметно начинается заново), и звёзды, летящие навстречу.
//
// Внизу — мир: холмы и лес. Звезда над ними в офлайне едва тлеет, в онлайне восходит как солнце.
//
// Пока идёт загрузка, к линиям снаружи без конца стягиваются их бледные следы: каждый проходит половину оставшегося
// пути, потом половину половины и так далее. Это и есть асимптота: сближение не прекращается и не заканчивается.
//
// Слои от дальнего к ближнему: небо, туманность, звезда и холмы (рисуются один раз в кэш) → звёзды → сетка → линии.
// В покое сцена дрейфует с пониженной частотой кадров, а во время игры и в неактивном окне замирает совсем.
// Если компьютер не успевает, сцена сама переходит в лёгкий режим (см. `watchSpeed`).

import { mix, rotate } from "./color";
import { onLight } from "./light";
import type { Tokens } from "./themes";

const GRID_STEP = 56;
const GRID_HOME = 0.022;
const GRID_INTRO = 0.15;
const INTRO_MS = 1900;
const MORPH_SPEED = 6;
/** Дрейф звёзд в покое и частота кадров для него. */
const DRIFT = 0.012;
const DRIFT_FPS = 12;
const STARS = 170;
/** Линии в покое: плавность поворота и расстояние между ними у звезды. К концу загрузки остаётся указанная доля. */
const [BEND, BEND_LEFT] = [9500, 0.6];
const [GAP, GAP_LEFT] = [96, 0.125];
/** Следы, стягивающиеся к каждой линии: сколько их и насколько далеко появляется самый дальний. */
const [TRACES, TRACE_SPREAD] = [4, 1.5];
/** Пока небо меняется, оно рисуется с этой долей чёткости; полная возвращается, когда оно столько мс не менялось. */
const [DRAFT, SETTLE_MS] = [0.5, 120];
/** Лёгкий режим включается, если из стольких кадров подряд большинство длилось дольше указанного (мс). */
const [WATCH_FRAMES, SLOW_FRAME] = [45, 26];
const LITE_FRAME = 30;
/** Размер картинки, в которой считается туманность; на экране она плавно растягивается. */
const [GAS_W, GAS_H] = [320, 200];

/** Гряды холмов от дальней к ближней: высота над нижним краем, размах, частота (в долях высоты и ширины окна). */
const RIDGES = [
  { base: 0.25, swing: 0.085, waves: 2.1, seed: 3 },
  { base: 0.165, swing: 0.06, waves: 3.1, seed: 17 },
  { base: 0.085, swing: 0.045, waves: 4.3, seed: 29 },
];

interface View {
  /** Вертикаль, вдоль которой линии прилетают. */
  x0: number;
  /** Горизонталь, к которой они сближаются. */
  axis: number;
  /** Плавность поворота. */
  bend: number;
  /** Расстояние между линиями далеко справа. */
  gap: number;
  /** Видимость линий: на экранах со списками они убраны, а небо притушено. */
  lines: number;
}

interface Star {
  angle: number;
  /** Начальное удаление от точки схода, 0..1. */
  start: number;
  /** Близость: ближние крупнее и летят быстрее. */
  near: number;
  accent: boolean;
}

/** Повторяемая «случайность»: небо одинаковое при каждом запуске. */
function random(seed: number) {
  return () => {
    seed = (seed * 1664525 + 1013904223) >>> 0;
    return seed / 2 ** 32;
  };
}

/** Облака газа: сумма нескольких слоёв плавного шума. Возвращает прозрачность каждой точки. */
function makeClouds(width: number, height: number, seed: number): Uint8ClampedArray {
  const next = random(seed);
  const size = 64;
  const lattice = Float32Array.from({ length: size * size }, next);
  const at = (x: number, y: number) => lattice[(y & (size - 1)) * size + (x & (size - 1))];
  // Вызывается больше миллиона раз при запуске, поэтому без временных массивов.
  const noise = (x: number, y: number) => {
    const ix = Math.floor(x);
    const iy = Math.floor(y);
    const tx = x - ix;
    const ty = y - iy;
    const fx = tx * tx * (3 - 2 * tx);
    const fy = ty * ty * (3 - 2 * ty);
    const top = at(ix, iy) * (1 - fx) + at(ix + 1, iy) * fx;
    const bottom = at(ix, iy + 1) * (1 - fx) + at(ix + 1, iy + 1) * fx;
    return top * (1 - fy) + bottom * fy;
  };
  const cloud = (x: number, y: number) => {
    let sum = 0;
    let weight = 0.5;
    for (let octave = 0; octave < 5; octave++, x = x * 2.03 + 7, y = y * 2.03 + 3, weight /= 2) sum += noise(x, y) * weight;
    return sum;
  };
  const alpha = new Uint8ClampedArray(width * height);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const u = (x / width) * 4.2;
      const v = (y / height) * 2.6;
      // Облако искажено другим облаком: получаются волокна, а не пятна.
      const warp = cloud(u + 11, v + 5) * 2.4;
      const density = Math.max(0, cloud(u + warp, v + warp * 0.6) - 0.4) / 0.4;
      alpha[y * width + x] = 255 * density ** 1.5;
    }
  }
  return alpha;
}

export class Scene {
  private ctx: CanvasRenderingContext2D;
  private sky = document.createElement("canvas");
  private skyKey = "";
  private skyChanged = 0;
  private skyDraft = false;
  /** Контуры холмов зависят только от размера окна. */
  private hills: { key: string; paths: Path2D[] } = { key: "", paths: [] };
  private clouds: HTMLCanvasElement[] = [];
  private stars: Star[];
  private width = 0;
  private height = 0;
  private view: View = { x0: 0, axis: 0, bend: 1, gap: GAP, lines: 1 };
  private target: View = { ...this.view };
  /** Пройденный путь: один шаг — одно удвоение масштаба. */
  private travel = 0;
  private speed = 0;
  private targetSpeed = 0;
  private boost = 0;
  private paused = false;
  private progress: number | null = null;
  /** Лёгкий режим для слабых компьютеров и счётчики, по которым он включается. */
  private lite = false;
  private watched = { frames: 0, slow: 0 };
  /** Смещение от курсора: ближние звёзды сдвигаются сильнее, появляется глубина. */
  private look = { x: 0, y: 0, toX: 0, toY: 0 };
  private intro: { start: number; done: () => void } | null = null;
  private gridAlpha = GRID_HOME;
  private introBend = 1;
  private frame = 0;
  private timer = 0;
  private last = 0;
  /** Прошлый кадр сразу заказал следующий: только между такими кадрами время говорит о скорости компьютера. */
  private flowing = false;
  private colors: Tokens | null = null;
  private level = 0;
  private cleanup: (() => void)[] = [];
  private still = matchMedia("(prefers-reduced-motion: reduce)");

  constructor(private canvas: HTMLCanvasElement) {
    this.ctx = canvas.getContext("2d", { alpha: false })!;
    const next = random(26);
    this.stars = Array.from({ length: STARS }, () => ({
      angle: next() * Math.PI * 2, start: next(), near: 0.25 + 0.75 * next() ** 3, accent: next() > 0.8,
    }));
    for (const seed of [7, 41]) {
      const layer = document.createElement("canvas");
      [layer.width, layer.height] = [GAS_W, GAS_H];
      const context = layer.getContext("2d")!;
      const image = context.createImageData(GAS_W, GAS_H);
      makeClouds(GAS_W, GAS_H, seed).forEach((a, i) => (image.data[i * 4 + 3] = a));
      context.putImageData(image, 0, 0);
      this.clouds.push(layer);
    }

    const observer = new ResizeObserver(() => this.resize());
    observer.observe(canvas);
    this.resize();

    const wake = () => this.wake();
    const move = (e: PointerEvent) => {
      if (this.still.matches || this.paused) return;
      this.look.toX = e.clientX / this.width - 0.5;
      this.look.toY = e.clientY / this.height - 0.5;
      this.wake();
    };
    window.addEventListener("focus", wake);
    window.addEventListener("pointermove", move);
    this.cleanup.push(
      () => observer.disconnect(),
      () => window.removeEventListener("focus", wake),
      () => window.removeEventListener("pointermove", move),
      onLight((tokens, level) => {
        this.colors = tokens;
        this.level = level;
        this.wake();
      }),
    );
  }

  destroy() {
    cancelAnimationFrame(this.frame);
    clearTimeout(this.timer);
    this.cleanup.forEach((f) => f());
  }

  /** Заставка: линии влетают, поворачивают и мчатся к звезде. Промис завершается, когда пора показать интерфейс. */
  playIntro(): Promise<void> {
    if (this.still.matches) return Promise.resolve();
    const { width: w, height: h } = this;
    this.introBend = h * 34;
    this.view = { x0: w * 0.3, axis: h / 2, bend: this.introBend, gap: 150, lines: 1 };
    this.target = { ...this.view };
    return new Promise((resolve) => {
      this.intro = { start: performance.now(), done: resolve };
      this.wake();
    });
  }

  skipIntro() {
    this.intro?.done();
    this.intro = null;
  }

  /** Куда линии должны прийти на главном экране (координаты окна). */
  place(x0: number, axis: number) {
    const first = this.view.x0 === 0;
    Object.assign(this.target, { x0, axis });
    this.aim();
    if (first && !this.intro) Object.assign(this.view, this.target);
    this.wake();
  }

  /** `progress`: null — покой, 0..1 — идёт загрузка (линии сближаются вместе с ней). */
  setProgress(progress: number | null) {
    this.progress = progress;
    this.aim();
    this.targetSpeed = progress === null || this.still.matches ? 0 : 0.5;
    this.wake();
  }

  /** Чем больше загружено, тем ближе линии друг к другу по всей длине. */
  private aim() {
    const done = this.progress ?? 0;
    this.target.gap = GAP * (1 - (1 - GAP_LEFT) * done);
    this.target.bend = BEND * (1 - (1 - BEND_LEFT) * done);
  }

  /** Короткий рывок к звезде: игра запускается. */
  rush() {
    if (this.still.matches) return;
    this.boost = 3.2;
    this.wake();
  }

  setLinesVisible(visible: boolean) {
    this.target.lines = visible ? 1 : 0;
    this.wake();
  }

  setPaused(paused: boolean) {
    this.paused = paused;
    this.wake();
  }

  private resize() {
    const ratio = this.ratio;
    this.width = this.canvas.clientWidth;
    this.height = this.canvas.clientHeight;
    this.canvas.width = Math.round(this.width * ratio);
    this.canvas.height = Math.round(this.height * ratio);
    this.ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    // Новый размер очищает холст. Рисуем сразу, иначе при растягивании окна фон мигал бы.
    if (!this.intro) this.draw(Infinity);
    this.wake();
  }

  /** Точек холста на точку окна. Выше двойной чёткости разницы не видно, а работы вчетверо больше. */
  private get ratio() {
    return Math.min(window.devicePixelRatio || 1, this.lite ? 1 : 2);
  }

  /** Считает медленные кадры. Если их большинство, навсегда (до перезапуска) включает лёгкий режим: 30 кадров в секунду,
   *  обычная чёткость, вдвое меньше звёзд, стекло без размытия (`:root.lite` в base.css). */
  private watchSpeed(gap: number) {
    if (this.lite || gap <= 0 || gap > 400) return; // длинный перерыв — это покой или свёрнутое окно
    const { watched } = this;
    watched.frames++;
    if (gap > SLOW_FRAME) watched.slow++;
    if (watched.frames < WATCH_FRAMES) return;
    if (watched.slow > WATCH_FRAMES * 0.6) {
      this.lite = true;
      document.documentElement.classList.add("lite");
      this.resize();
    }
    watched.frames = watched.slow = 0;
  }

  private wake() {
    if (this.frame) return;
    clearTimeout(this.timer);
    this.timer = 0;
    this.frame = requestAnimationFrame(this.tick);
  }

  private tick = (now: number) => {
    this.frame = 0;
    // Небольшой запас: кадры приходят не точно по часам.
    if (this.lite && now - this.last < LITE_FRAME - 4) return this.wake();
    const dt = Math.min(0.05, Math.max(0, (now - this.last) / 1000));
    if (this.flowing) this.watchSpeed(now - this.last);
    this.last = now;

    let moving = false;
    const ease = this.still.matches ? 1 : 1 - Math.exp(-MORPH_SPEED * dt);
    if (!this.intro) {
      for (const key of Object.keys(this.view) as (keyof View)[]) {
        const rest = this.target[key] - this.view[key];
        if (Math.abs(rest) < (key === "lines" ? 0.004 : 0.2)) this.view[key] = this.target[key];
        else {
          this.view[key] += rest * ease;
          moving = true;
        }
      }
      if (this.gridAlpha > GRID_HOME) {
        this.gridAlpha = Math.max(GRID_HOME, this.gridAlpha - 0.16 * dt);
        moving = true;
      }
    }
    const { look } = this;
    const [dx, dy] = [look.toX - look.x, look.toY - look.y];
    if (Math.abs(dx) + Math.abs(dy) > 0.002) {
      look.x += dx * ease * 0.6;
      look.y += dy * ease * 0.6;
      moving = true;
    }
    this.speed += (this.targetSpeed - this.speed) * (1 - Math.exp(-3 * dt));
    this.boost *= Math.exp(-2.2 * dt);
    if (this.boost < 0.02) this.boost = 0;
    if (this.targetSpeed === 0 && this.speed < 0.01) this.speed = 0;

    let head = Infinity;
    if (this.intro) {
      const t = Math.min(1, Math.max(0, (now - this.intro.start) / INTRO_MS));
      // Первая половина: линии летят навстречу и поворачивают. Вторая: сближаются, сетка разгоняется.
      const fly = Math.min(1, t / 0.5);
      const nearest = this.introBend / (this.height * 0.62);
      head = nearest * (this.width / nearest) ** (fly * fly * (3 - 2 * fly));
      const close = Math.max(0, (t - 0.25) / 0.75);
      this.view.gap = 9 + 141 * Math.exp(-4 * close);
      this.view.bend = this.introBend * Math.exp(-2.2 * close);
      this.boost = 0.4 + 3.4 * close;
      this.gridAlpha = GRID_INTRO;
      if (t >= 1) this.skipIntro();
      moving = true;
    }

    const active = moving || this.speed > 0 || this.boost > 0;
    const drifting = !this.still.matches && !this.paused && document.hasFocus() && !document.hidden;
    this.travel += (this.speed + this.boost + (drifting ? DRIFT : 0)) * dt;

    this.draw(head);
    this.flowing = active;
    if (active) this.wake();
    else if (this.skyDraft) this.timer = window.setTimeout(() => this.wake(), SETTLE_MS);
    else if (drifting) this.timer = window.setTimeout(() => this.wake(), 1000 / DRIFT_FPS);
  };

  /** Точка схода, она же звезда: справа, на оси линий. За курсором не сдвигается, как и сама звезда на небе. */
  private get focus() {
    return { x: this.width * 0.9, y: this.view.axis || this.height / 2 };
  }

  private draw(head: number) {
    const { ctx, width: w, height: h, view, colors } = this;
    if (!colors || !w) return;
    ctx.globalAlpha = 1;
    this.drawSky(colors);
    ctx.drawImage(this.sky, 0, 0, w, h);
    this.drawStars(colors);
    this.drawGrid(colors);
    if (view.lines < 1) {
      ctx.globalAlpha = 0.72 * (1 - view.lines);
      ctx.fillStyle = colors.bg;
      ctx.fillRect(0, 0, w, h);
    }
    if (view.lines > 0.01) {
      if (!this.intro) this.drawTraces(colors);
      this.drawBranch(colors.accent, -1, head);
      this.drawBranch(colors.ink, 1, head);
    }
  }

  /** Небо меняется только вместе с цветами, размером окна или точкой схода, поэтому хранится готовым.
   *  Пока оно меняется каждый кадр (рассвет, растягивание окна), рисуется вчетверо меньше точек. */
  private drawSky(colors: Tokens) {
    const { width: w, height: h, level } = this;
    const { x: fx, y: fy } = this.focus;
    const key = [w, h, Math.round(fy), level.toFixed(3), colors.bg, colors.accent, colors.ink].join();
    const now = performance.now();
    if (key === this.skyKey) {
      if (!this.skyDraft || now - this.skyChanged < SETTLE_MS) return;
      this.skyDraft = false;
    } else {
      this.skyDraft = this.skyKey !== "";
      this.skyKey = key;
      this.skyChanged = now;
    }
    const ratio = this.ratio * (this.skyDraft ? DRAFT : 1);
    this.sky.width = Math.round(w * ratio);
    this.sky.height = Math.round(h * ratio);
    const ctx = this.sky.getContext("2d")!;
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    ctx.fillStyle = colors.bg;
    ctx.fillRect(0, 0, w, h);

    const glow = (x: number, y: number, radius: number, color: string, stops: [number, number][]) => {
      const gradient = ctx.createRadialGradient(x, y, 0, x, y, radius);
      for (const [at, alpha] of stops) gradient.addColorStop(at, color + Math.round(alpha * 255).toString(16).padStart(2, "0"));
      ctx.fillStyle = gradient;
      ctx.fillRect(0, 0, w, h);
    };

    // Туманность: два слоя газа. Гуще у звезды, слева под текстом почти прозрачна.
    const deep = rotate(colors.accent, -42, 0.5, 1.1); // соседний оттенок: одноцветный газ выглядел бы плоским
    [deep, colors.accent].forEach((color, i) => {
      const layer = document.createElement("canvas");
      [layer.width, layer.height] = [GAS_W, GAS_H];
      const gas = layer.getContext("2d")!;
      gas.drawImage(this.clouds[i], 0, 0);
      gas.globalCompositeOperation = "source-in";
      const [cx, cy] = [(fx / w) * GAS_W, (fy / h) * GAS_H];
      const fade = gas.createRadialGradient(cx, cy, 0, cx, cy, GAS_W * 0.75);
      fade.addColorStop(0, color);
      fade.addColorStop(0.5, color + "60");
      fade.addColorStop(1, color + "08");
      gas.fillStyle = fade;
      gas.fillRect(0, 0, GAS_W, GAS_H);
      ctx.globalAlpha = (0.2 + 0.28 * level) * (i ? 0.55 : 1);
      ctx.drawImage(layer, 0, 0, w, h);
    });
    ctx.globalAlpha = 1;

    // Звезда: мягкий свет на всё небо и маленькое яркое ядро.
    glow(fx, fy, w * (0.14 + 0.5 * level), colors.accent, [[0, 0.16 + 0.32 * level], [0.35, 0.05 + 0.11 * level], [1, 0]]);
    const white = mix(colors.accent, colors.ink, 0.75);
    glow(fx, fy, 34 + 80 * level, white, [[0, 0.25 + 0.35 * level], [0.2, 0.08 + 0.2 * level], [1, 0]]);
    glow(fx, fy, 6 + 15 * level, white, [[0, 1], [0.6, 0.85], [1, 0]]);

    // Заря над горизонтом
    const dawn = ctx.createLinearGradient(0, h * 0.4, 0, h * 0.86);
    dawn.addColorStop(0, colors.accent + "00");
    dawn.addColorStop(1, colors.accent + Math.round(28 + 62 * level).toString(16));
    ctx.fillStyle = dawn;
    ctx.fillRect(0, 0, w, h);

    this.drawHills(ctx, colors, fx);
  }

  /** Высота гряды `index` в точке x (координата y). Сумма трёх волн выглядит как холмы, а не как синусоида. */
  private ridge(index: number, x: number): number {
    const { base, swing, waves, seed } = RIDGES[index];
    const t = (x / this.width) * waves * Math.PI + seed;
    const wave = Math.sin(t) * 0.55 + Math.sin(t * 2.3 + seed) * 0.28 + Math.sin(t * 5.1 + seed * 2) * 0.1;
    return this.height * (1 - base - swing * wave);
  }

  private hillPaths(): Path2D[] {
    const { width: w, height: h } = this;
    const key = `${w}x${h}`;
    if (this.hills.key === key) return this.hills.paths;
    const next = random(5);
    const paths = RIDGES.map((_, i) => {
      const path = new Path2D();
      path.moveTo(0, h);
      for (let x = 0; x <= w + 4; x += 4) path.lineTo(x, this.ridge(i, x));
      path.lineTo(w, h);
      // Лес: ели стоят группами, на ближних грядах крупнее
      if (i > 0) {
        const tall = h * [0, 0.034, 0.062][i];
        for (let x = 0; x < w; x += tall * 0.3) {
          const grove = Math.sin(x * 0.011 + i * 4) + Math.sin(x * 0.027 + i);
          const height = tall * (0.55 + 0.6 * next());
          if (grove + next() * 0.7 < 0.75) continue;
          const y = this.ridge(i, x) + 3;
          const half = height * 0.2;
          path.moveTo(x, y - height);
          for (const [side, down] of [[0.45, 0.4], [0.25, 0.4], [0.75, 0.7], [0.45, 0.7], [1, 1]]) path.lineTo(x + half * side, y - height * (1 - down));
          for (const [side, down] of [[1, 1], [0.45, 0.7], [0.75, 0.7], [0.25, 0.4], [0.45, 0.4]]) path.lineTo(x - half * side, y - height * (1 - down));
          path.closePath();
        }
      }
      return path;
    });
    this.hills = { key, paths };
    return paths;
  }

  private drawHills(ctx: CanvasRenderingContext2D, colors: Tokens, sunX: number) {
    const { height: h, width: w, level } = this;
    const shadow = mix(colors.bg, "#000000", 0.45);
    this.hillPaths().forEach((path, i) => {
      // Дальние гряды растворены в дымке цвета зари, ближняя почти чёрная
      const haze = [0.3, 0.14, 0.03][i] * (0.75 + 0.45 * level);
      const top = h * (1 - RIDGES[i].base - RIDGES[i].swing);
      const fill = ctx.createLinearGradient(0, top, 0, h);
      fill.addColorStop(0, mix(shadow, colors.accent, haze));
      fill.addColorStop(1, mix(shadow, colors.accent, haze * 0.35));
      ctx.fillStyle = fill;
      ctx.fill(path);
      // Свет звезды скользит по склонам рядом с ней
      const light = ctx.createRadialGradient(sunX, top, 0, sunX, top, w * 0.45);
      light.addColorStop(0, colors.accent + Math.round((0.1 + 0.22 * level) * (1 - i * 0.3) * 255).toString(16).padStart(2, "0"));
      light.addColorStop(1, colors.accent + "00");
      ctx.fillStyle = light;
      ctx.fill(path);
    });
  }

  private drawStars(colors: Tokens) {
    const { ctx, width: w, height: h, look } = this;
    const { x: fx, y: fy } = this.focus;
    const reach = Math.hypot(w, h) * 1.05;
    const rush = this.speed + this.boost;
    const hidden = (x: number, y: number) => y > this.ridge(0, x); // за холмами звёзд не видно
    for (let i = this.lite ? 1 : 0; i < this.stars.length; i += this.lite ? 2 : 1) {
      const star = this.stars[i];
      const at = (star.start + this.travel * 0.22 * star.near) % 1;
      const r = at ** 1.4 * reach;
      const [cos, sin] = [Math.cos(star.angle), Math.sin(star.angle)];
      // Сдвиг за курсором растёт с удалением: у самой звезды он нулевой, поэтому вылетают всегда точно из неё.
      const place = (r: number) => {
        const shift = 26 * star.near * Math.min(1, r / (reach * 0.35));
        return [fx + cos * r - look.x * shift, fy + sin * r - look.y * shift];
      };
      const [x, y] = place(r);
      const size = 0.5 + 1.1 * star.near;
      // Звезда ушла, только когда за край ушёл и конец её хвоста: так она улетает за рамку, а не гаснет на ней.
      const tail = rush > 0.15 ? Math.min(r, rush * star.near * (10 + r * 0.11)) : 0;
      const [endX, endY] = place(r - tail);
      if (Math.max(x, endX) < -size || Math.max(y, endY) < -size || Math.min(x, endX) > w + size) continue;
      if (hidden(endX, endY)) continue;
      // Появляются из глубины постепенно и гаснут у края
      ctx.globalAlpha = Math.min(1, at * 6, (1 - at) * 8) * (0.25 + 0.65 * star.near);
      ctx.fillStyle = ctx.strokeStyle = star.accent ? colors.accent : colors.ink;
      if (tail) {
        // Голова уже за холмом: рисуем хвост до его края, край ищем делением пополам.
        let [from, to] = [0, 1];
        if (hidden(x, y)) {
          for (let step = 0; step < 6; step++) {
            const middle = (from + to) / 2;
            if (hidden(endX + (x - endX) * middle, endY + (y - endY) * middle)) to = middle;
            else from = middle;
          }
          to = from;
        }
        ctx.lineWidth = Math.min(2, size);
        ctx.beginPath();
        ctx.moveTo(endX, endY);
        ctx.lineTo(endX + (x - endX) * to, endY + (y - endY) * to);
        ctx.stroke();
      } else {
        ctx.globalAlpha *= Math.min(1, (this.ridge(0, x) - y) / 12); // заходит за холм плавно
        ctx.beginPath();
        ctx.arc(x, y, size * 0.8, 0, Math.PI * 2);
        ctx.fill();
      }
    }
  }

  private drawGrid(colors: Tokens) {
    const { ctx, width: w, height: h } = this;
    const { x: fx, y: fy } = this.focus;
    const zoom = this.travel % 1;
    const step = GRID_STEP * 2 ** zoom;
    ctx.strokeStyle = colors.ink;
    ctx.lineWidth = 1;
    // Нечётные линии проявляются, пока сетка растёт; к моменту удвоения они неотличимы от чётных.
    for (const odd of [0, 1]) {
      ctx.globalAlpha = this.gridAlpha * (odd ? zoom : 1);
      if (ctx.globalAlpha < 0.002) continue;
      ctx.beginPath();
      const along = (focus: number, size: number, line: (at: number) => void) => {
        let n = Math.ceil(-focus / step);
        if (Math.abs(n % 2) !== odd) n++;
        for (; focus + n * step < size; n += 2) line(focus + n * step);
      };
      along(fx, w, (x) => (ctx.moveTo(x, 0), ctx.lineTo(x, h)));
      along(fy, h, (y) => (ctx.moveTo(0, y), ctx.lineTo(w, y)));
      ctx.stroke();
    }
  }

  /** Следы видны, только пока сцена летит. Все идут с одной скоростью сближения, поэтому круг замыкается незаметно. */
  private drawTraces(colors: Tokens) {
    const { ctx, view } = this;
    const strength = Math.min(1, (this.speed + this.boost) / 0.4) * view.lines;
    if (strength < 0.02) return;
    ctx.lineWidth = 1.25;
    for (let i = 0; i < TRACES; i++) {
      const age = (this.travel + i) % TRACES;
      const alpha = Math.min(1, age, (TRACES - age) * 0.8) * 0.42 * strength;
      if (alpha < 0.01) continue;
      const scale = 1 + TRACE_SPREAD * 2 ** -age;
      for (const side of [-1, 1] as const) {
        const path = this.branch(side, Infinity, scale);
        if (!path) continue;
        ctx.strokeStyle = this.fade(side < 0 ? colors.accent : colors.ink);
        ctx.globalAlpha = alpha;
        ctx.stroke(path);
      }
    }
  }

  /** Ветвь гиперболы; `scale` отодвигает её от оси во столько раз. */
  private branch(side: 1 | -1, head: number, scale = 1): Path2D | null {
    const { width: w, height: h, view } = this;
    const [bend, gap] = [view.bend * scale, view.gap * scale];
    const end = Math.min(head, w - view.x0 + 20);
    const start = bend / (Math.max(view.axis, h - view.axis) + 40);
    if (end <= start) return null;
    const path = new Path2D();
    // Шаг растёт вместе с x: у вертикального участка точки нужны чаще.
    for (let u = start; ; u = Math.min(end, u * 1.06)) {
      path.lineTo(view.x0 + u, view.axis + side * (gap / 2 + bend / u));
      if (u >= end) break;
    }
    return path;
  }

  /** Издалека линия едва видна, у звезды светится. */
  private fade(color: string): CanvasGradient {
    const { ctx, width: w, view } = this;
    const fade = ctx.createLinearGradient(view.x0, 0, view.x0 + (w - view.x0) * 0.8, 0);
    fade.addColorStop(0, color + "55");
    fade.addColorStop(1, color);
    return fade;
  }

  private drawBranch(color: string, side: 1 | -1, head: number) {
    const { ctx, view } = this;
    const path = this.branch(side, head);
    if (!path) return;
    ctx.strokeStyle = this.fade(color);
    ctx.lineJoin = "round";
    for (const [lineWidth, alpha] of [[6, 0.1], [2, 1]]) {
      ctx.lineWidth = lineWidth;
      ctx.globalAlpha = alpha * view.lines;
      ctx.stroke(path);
    }
  }
}
