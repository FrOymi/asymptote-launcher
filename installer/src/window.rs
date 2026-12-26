//! Окно установщика: одно, без страниц «Далее». Линии асимптоты показывают ход установки.
//! Перерисовывается только по событиям; таймер работает, лишь пока идёт установка.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Instant;

use windows::core::{w, Result, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, ScreenToClient, PAINTSTRUCT};
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::install::{self, Fault, Installed};
use crate::paint::{body, color, display, Painter, Rect};
use crate::texts::texts;

const W: f32 = 640.0;
const H: f32 = 400.0;
const PAD: f32 = 40.0;
/// Полоса с линиями: середина между ними.
const AXIS: f32 = 208.0;
const MAIN: Rect = Rect::new(W - PAD - 216.0, 292.0, 216.0, 64.0);
const CLOSE: Rect = Rect::new(W - 46.0, 0.0, 46.0, 36.0);
const MINIMIZE: Rect = Rect::new(W - 92.0, 0.0, 46.0, 36.0);
const LEFT_WIDTH: f32 = MAIN.x - PAD - 24.0;
/// Галочка вместе с подписью
const DESKTOP_WIDTH: f32 = 230.0;

/// Установка занимает пару секунд. Показываем её не короче этого, иначе не заметить, что она вообще прошла.
const SHORTEST: f32 = 2.4;
/// Сколько после установки кнопка дышит светом (потом горит ровно, и окно больше не перерисовывается).
const AFTERGLOW: f32 = 5.0;

/// Обновление, начатое из лаунчера: сколько «Готово» видно до того, как он откроется сам.
const GOODBYE: f32 = 1.0;

const TIMER: usize = 1;
/// Установка закончилась; wparam — 0 или номер ошибки + 1.
const WM_DONE: u32 = WM_APP + 1;
const FAULTS: [Fault; 5] = [Fault::Running, Fault::Folder, Fault::WebView, Fault::Space, Fault::Broken];

#[derive(Clone, Copy, PartialEq)]
enum State {
    Ready,
    Working,
    Failed(Fault),
    Done,
}

#[derive(Clone, Copy, PartialEq)]
enum Control {
    Main,
    Folder,
    Desktop,
    Minimize,
    Close,
}

struct App {
    painter: Painter,
    state: State,
    /// Лаунчер, который уже стоял до запуска установщика
    old: Option<Installed>,
    dir: PathBuf,
    desktop: bool,
    /// Обновление начато из лаунчера: ставим сразу и сами открываем его снова
    auto: bool,
    webview: bool,
    hover: Option<Control>,
    pressed: Option<Control>,
    focus: Control,
    /// Рамка вокруг выбранного видна только тем, кто ходит клавиатурой
    keyboard: bool,
    folder_link: Rect,
    /// Насколько сошлись линии: 0..1
    progress: f32,
    finished: bool,
    /// Секунды с появления «Готово»
    done_for: f32,
    started: Instant,
    last: Instant,
    flow: f32,
    animate: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Системные вызовы могут вернуться в это же окно, поэтому внутри `with` их не делаем.
fn with<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|cell| cell.try_borrow_mut().ok().and_then(|mut app| app.as_mut().map(f)))
}

impl App {
    fn new(update: bool) -> Result<Self> {
        let old = install::installed();
        let mut animate = windows::core::BOOL(1);
        unsafe {
            let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut animate).cast()), Default::default());
        }
        Ok(Self {
            painter: Painter::new()?,
            state: State::Ready,
            dir: old.as_ref().map_or_else(install::default_dir, |old| old.dir.clone()),
            desktop: old.is_none() || install::desktop_shortcut_exists(),
            auto: update && old.is_some(),
            old,
            webview: install::has_webview(),
            hover: None,
            pressed: None,
            focus: Control::Main,
            keyboard: false,
            folder_link: Rect::new(0.0, 0.0, 0.0, 0.0),
            progress: 0.0,
            finished: false,
            done_for: 0.0,
            started: Instant::now(),
            last: Instant::now(),
            flow: 0.0,
            animate: animate.as_bool(),
        })
    }

    /// Папку показываем, пока её ещё можно сменить. Обновление всегда ставится на прежнее место.
    fn can_choose_folder(&self) -> bool {
        self.old.is_none() && matches!(self.state, State::Ready | State::Failed(Fault::Folder | Fault::Space))
    }

    fn desktop_box() -> Rect {
        Rect::new(PAD, 332.0, 18.0, 18.0)
    }

    fn area(&self, control: Control) -> Option<Rect> {
        match control {
            Control::Main => (self.state != State::Working).then_some(MAIN),
            Control::Folder => self.can_choose_folder().then_some(self.folder_link),
            Control::Desktop => (self.state == State::Ready).then_some(Rect::new(PAD, 326.0, DESKTOP_WIDTH, 30.0)),
            Control::Minimize => Some(MINIMIZE),
            Control::Close => (self.state != State::Working).then_some(CLOSE),
        }
    }

    fn at(&self, x: f32, y: f32) -> Option<Control> {
        [Control::Main, Control::Folder, Control::Desktop, Control::Minimize, Control::Close]
            .into_iter()
            .find(|&control| self.area(control).is_some_and(|area| area.contains(x, y)))
    }

    fn next_focus(&mut self, back: bool) {
        let order: Vec<_> = [Control::Main, Control::Folder, Control::Desktop].into_iter().filter(|&c| self.area(c).is_some()).collect();
        let Some(len) = Some(order.len()).filter(|&len| len > 0) else { return };
        let now = order.iter().position(|&c| c == self.focus).unwrap_or(0);
        self.focus = order[(now + if back { len - 1 } else { 1 }) % len];
        self.keyboard = true;
    }

    fn button(&self) -> &'static str {
        let t = texts();
        match self.state {
            State::Ready if self.old.as_ref().is_some_and(|old| old.version == install::VERSION) => t.reinstall,
            State::Ready if self.old.is_some() => t.update,
            State::Ready => t.install,
            State::Working => t.installing,
            State::Failed(_) => t.retry,
            State::Done => t.launch,
        }
    }

    fn subtitle(&self) -> String {
        let t = texts();
        let old = self.old.as_ref().map_or("", |old| &old.version);
        let line = match self.state {
            State::Done => t.installed,
            _ if self.old.is_some() && old != install::VERSION => t.upgrade,
            _ => t.about,
        };
        line.replace("{old}", old).replace("{new}", install::VERSION)
    }

    /// Шаг анимации. Возвращает false, когда двигаться больше нечему.
    fn step(&mut self) -> bool {
        let dt = self.last.elapsed().as_secs_f32().min(0.05);
        self.last = Instant::now();
        self.flow = (self.flow + dt * 0.55) % 1.0;
        let elapsed = self.started.elapsed().as_secs_f32();
        if matches!(self.state, State::Failed(_)) {
            return false;
        }
        if self.state == State::Done {
            self.done_for += dt;
            return self.auto || (self.animate && self.done_for < AFTERGLOW);
        }
        if self.finished && (elapsed > SHORTEST || !self.animate) {
            // Доводим свет до края кнопки и только потом говорим «Готово»
            self.progress = (self.progress + dt * 0.9).min(1.0);
            if self.progress >= 1.0 || !self.animate {
                self.progress = 1.0;
                self.done_for = if self.animate { 0.0 } else { AFTERGLOW };
                self.state = State::Done;
                return self.auto || self.animate;
            }
        } else {
            // Точного хода установщик не сообщает. Начинаем бодро, дальше всё медленнее, но не замираем: первый запуск
            // нового файла Windows проверяет секунд десять, а WebView2 качается минуту.
            let slow = if self.webview { 1.0 } else { 12.0 };
            let part = |time: f32| 1.0 - (-elapsed / (time * slow)).exp();
            let goal = 0.6 * part(1.2) + 0.35 * part(9.0);
            self.progress += (goal - self.progress) * (1.0 - (-dt * 5.0).exp());
        }
        true
    }

    fn paint(&mut self, hwnd: HWND, width: u32, height: u32, dpi: f32) -> Result<()> {
        self.painter.begin(hwnd, width, height, dpi)?;
        let drawn = self.draw();
        self.painter.end()?;
        drawn
    }

    fn draw(&mut self) -> Result<()> {
        let (p, t) = (&self.painter, texts());
        p.background(H)?;

        // Верхний угол: свернуть и закрыть
        for (control, area) in [(Control::Minimize, MINIMIZE), (Control::Close, CLOSE)] {
            let hot = self.hover == Some(control);
            if hot {
                p.fill(area, 0.0, if control == Control::Close { 0xc93a20 } else { color::INK }, if control == Control::Close { 1.0 } else { 0.12 })?;
            }
            let alpha = if self.area(control).is_none() { 0.3 } else { 0.9 };
            let (x, y) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
            if control == Control::Close {
                p.line((x - 5.0, y - 5.0), (x + 5.0, y + 5.0), color::INK, alpha, 1.0)?;
                p.line((x + 5.0, y - 5.0), (x - 5.0, y + 5.0), color::INK, alpha, 1.0)?;
            } else {
                p.line((x - 5.0, y + 0.5), (x + 5.0, y + 0.5), color::INK, alpha, 1.0)?;
            }
        }

        // Крупный заголовок сменяется на «Готово»: это видно, даже если смотреть мимо кнопки
        let done = self.state == State::Done;
        let turn = if done { (self.done_for / 0.45).min(1.0) } else { 0.0 };
        let title = |text: &str, alpha: f32| p.text(text, PAD - 2.0, 94.0, W, display(74.0, 480, color::INK).alpha(alpha));
        if turn < 1.0 {
            title("Asymptote", (1.0 - turn * 2.0).max(0.0))?;
        }
        if turn > 0.0 {
            title(t.done, (turn * 2.0 - 1.0).max(0.0))?;
        }
        p.text(&self.subtitle(), PAD, 132.0, W - 2.0 * PAD, body(16.0, 400, color::MUTED))?;

        // Линии сходятся к правому краю и вместе с ходом установки, но никогда не касаются.
        let progress = self.progress;
        let gap = move |x: f32| {
            let far = 46.0 + (15.0 - 46.0) * progress;
            let near = 7.0 + (3.0 - 7.0) * progress;
            near + (far - near) / (1.0 + (x.max(-20.0) + 20.0) / (150.0 - 60.0 * progress))
        };
        let (flow, working, state) = (self.flow, self.state == State::Working, self.state);
        let light = move |at: f32| match state {
            State::Done => 1.0,
            // Пройденная часть горит, по ней течёт волна
            _ if working => {
                let lit = ((progress * 1.05 - at) / 0.12).clamp(0.0, 1.0);
                let wave = (0.5 + 0.5 * ((at * 1.5 - flow) * std::f32::consts::TAU).cos()).powi(3);
                0.3 + lit * (0.32 + 0.38 * wave)
            }
            _ => 0.42,
        };
        p.curve(W, |x| AXIS - gap(x), light, color::ACCENT)?;
        p.curve(W, |x| AXIS + gap(x), light, color::INK)?;

        // Слева внизу: выбор до установки, потом — что происходит
        let status = |title: &str, note: &str, title_color: u32| -> Result<()> {
            p.text(title, PAD, 318.0, LEFT_WIDTH, body(18.0, 600, title_color))?;
            p.text(note, PAD, 344.0, LEFT_WIDTH, body(14.0, 400, color::MUTED))?;
            Ok(())
        };
        let mut folder_y = None;
        match self.state {
            State::Ready => {
                folder_y = Some(308.0);
                if self.old.is_none() {
                    p.text(t.one_folder, PAD, 282.0, LEFT_WIDTH, body(14.0, 400, color::MUTED))?;
                }
                let r = Self::desktop_box();
                p.fill(r, 3.0, if self.desktop { color::ACCENT } else { color::INK }, if self.desktop { 0.38 } else { 0.06 })?;
                let hot = self.hover == Some(Control::Desktop);
                p.stroke(r.grow(-0.5), 3.0, if self.desktop { color::ACCENT } else if hot { color::INK } else { color::MUTED }, 1.0, 1.0)?;
                if self.desktop {
                    p.line((r.x + 4.5, r.y + 9.5), (r.x + 7.8, r.y + 12.8), color::INK, 1.0, 1.6)?;
                    p.line((r.x + 7.3, r.y + 12.8), (r.x + 13.8, r.y + 5.8), color::INK, 1.0, 1.6)?;
                }
                p.text(t.desktop, r.x + 28.0, 346.5, 230.0, body(16.0, 400, color::INK))?;
            }
            State::Working if self.webview => status(t.working.0, t.working.1, color::INK)?,
            State::Working => status(t.webview.0, t.webview.1, color::INK)?,
            State::Failed(fault) => {
                let (title, note) = t.fault(fault);
                p.text(title, PAD, 308.0, LEFT_WIDTH, body(17.0, 600, color::DANGER))?;
                p.text(note, PAD, 332.0, LEFT_WIDTH, body(14.0, 400, color::INK))?;
                if self.can_choose_folder() {
                    folder_y = Some(356.0);
                }
            }
            State::Done if self.desktop => status(t.ready, t.both_shortcuts, color::INK)?,
            State::Done => status(t.ready, t.menu_shortcut, color::INK)?,
        }
        if let Some(y) = folder_y {
            let style = body(14.0, 400, color::MUTED);
            if self.old.is_some() {
                p.text(t.kept, PAD, y, LEFT_WIDTH, body(15.0, 400, color::MUTED))?;
            } else {
                let link = body(14.0, 500, color::INK);
                let link_width = p.measure(t.change, link)?;
                let used = p.text(&self.dir.to_string_lossy(), PAD, y, LEFT_WIDTH - link_width - 12.0, style)?;
                let x = PAD + used.min(LEFT_WIDTH - link_width - 12.0) + 12.0;
                p.text(t.change, x, y, link_width + 4.0, link)?;
                let hot = self.hover == Some(Control::Folder);
                p.line((x, y + 4.5), (x + link_width, y + 4.5), color::INK, if hot { 1.0 } else { 0.45 }, 1.0)?;
                self.folder_link = Rect::new(x - 4.0, y - 16.0, link_width + 8.0, 24.0);
            }
        }

        let hot = self.hover == Some(Control::Main) && self.state != State::Working;
        let pressed = self.pressed == Some(Control::Main);
        let letters = |hex: u32, alpha: f32, text: &str| p.centered(text, MAIN, MAIN.y + 43.0, display(36.0, 560, hex).alpha(alpha));
        if done {
            // Вспышка, которая расходится от кнопки, и три спокойных «вдоха»
            let t = self.done_for;
            if t < 0.9 {
                let far = 34.0 * (1.0 - (1.0 - t / 0.9).powi(3));
                p.stroke(MAIN.grow(far), 6.0 + far, color::LIGHT, 0.55 * (1.0 - t / 0.9), 2.0)?;
            }
            let calm = (1.0 - t / AFTERGLOW).clamp(0.0, 1.0);
            let breath = 0.5 - 0.5 * (t / AFTERGLOW * 3.0 * std::f32::consts::TAU).cos();
            p.glow(MAIN, 6.0, 0.9 + 1.4 * breath * calm.sqrt() + if hot { 0.7 } else { 0.0 })?;
            p.lit(MAIN, 6.0, if pressed { 0.0 } else if hot { 1.0 } else { 0.35 })?;
            letters(color::ON_ACCENT, turn.max(0.15), self.button())?;
        } else if working {
            // Кнопка сама показывает ход: наполняется светом слева направо
            p.glass(MAIN, 6.0, 0.45)?;
            letters(color::MUTED, 1.0, self.button())?;
            let edge = MAIN.w * progress;
            p.inside(Rect::new(MAIN.x, MAIN.y, edge, MAIN.h), || {
                p.lit(MAIN, 6.0, 0.35)?;
                letters(color::ON_ACCENT, 1.0, self.button())
            })?;
        } else {
            p.glass(MAIN, 6.0, if pressed { 0.9 } else if hot { 1.25 } else { 1.0 })?;
            letters(color::INK, 1.0, self.button())?;
        }

        if self.keyboard {
            if let Some(area) = self.area(self.focus) {
                let grow = if self.focus == Control::Main { 4.0 } else { 0.0 };
                p.stroke(area.grow(grow), 5.0, color::ACCENT, 1.0, 2.0)?;
            }
        }
        Ok(())
    }
}

fn redraw(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn scale(hwnd: HWND) -> f32 {
    // Только в отладочной сборке: посмотреть на окно с другим масштабом экрана
    if let Some(scale) = cfg!(debug_assertions).then(|| std::env::var("ASYMPTOTE_SCALE").ok()?.parse().ok()).flatten() {
        return scale;
    }
    unsafe { GetDpiForWindow(hwnd) as f32 / 96.0 }
}

fn position(hwnd: HWND, lparam: LPARAM) -> (f32, f32) {
    let scale = scale(hwnd);
    let part = |shift: isize| ((lparam.0 >> shift) & 0xffff) as i16 as f32 / scale;
    (part(0), part(16))
}

fn start(hwnd: HWND) {
    let Some((dir, desktop, auto)) = with(|app| {
        app.state = State::Working;
        (app.progress, app.finished, app.done_for) = (0.0, false, 0.0);
        (app.started, app.last) = (Instant::now(), Instant::now());
        (app.hover, app.pressed) = (None, None);
        app.webview = install::has_webview();
        (app.dir.clone(), app.desktop, app.auto)
    }) else {
        return;
    };
    let animate = with(|app| app.animate).unwrap_or(false);
    unsafe {
        // Без анимации таймер лишь замечает окончание
        SetTimer(Some(hwnd), TIMER, if animate { 15 } else { 200 }, None);
    }
    redraw(hwnd);
    let window = hwnd.0 as isize;
    std::thread::spawn(move || {
        if auto {
            install::wait_for_exit(&dir);
        }
        let code = match install::install(&dir, desktop) {
            Ok(()) => 0,
            Err(fault) => 1 + FAULTS.iter().position(|&f| f == fault).unwrap_or(FAULTS.len() - 1),
        };
        unsafe {
            let _ = PostMessageW(Some(HWND(window as *mut _)), WM_DONE, WPARAM(code), LPARAM(0));
        }
    });
}

fn pick_folder(hwnd: HWND) -> Result<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        dialog.SetTitle(&HSTRING::from(texts().pick_folder))?;
        dialog.Show(Some(hwnd))?;
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = PathBuf::from(name.to_hstring().to_os_string());
        CoTaskMemFree(Some(name.0.cast()));
        Ok(path)
    }
}

fn activate(hwnd: HWND, control: Control) {
    let Some(state) = with(|app| app.area(control).map(|_| app.state)).flatten() else { return };
    match control {
        Control::Main if state == State::Done => {
            let dir = with(|app| app.dir.clone()).unwrap_or_default();
            if install::launch(&dir) {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            } else {
                with(|app| app.state = State::Failed(Fault::Broken));
            }
        }
        Control::Main => start(hwnd),
        Control::Folder => {
            if let Ok(chosen) = pick_folder(hwnd) {
                with(|app| {
                    app.dir = install::inside_chosen(chosen);
                    app.state = State::Ready;
                });
            }
        }
        Control::Desktop => {
            with(|app| app.desktop = !app.desktop);
        }
        Control::Minimize => unsafe {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        },
        Control::Close => unsafe {
            let _ = DestroyWindow(hwnd);
        },
    }
    redraw(hwnd);
}

fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let mut client = RECT::default();
    unsafe {
        BeginPaint(hwnd, &mut ps);
        let _ = GetClientRect(hwnd, &mut client);
    }
    let dpi = scale(hwnd) * 96.0;
    let failed = client.right > 0 && with(|app| app.paint(hwnd, client.right as u32, client.bottom as u32, dpi).is_err()).unwrap_or(false);
    unsafe {
        let _ = EndPaint(hwnd, &ps);
    }
    if failed {
        redraw(hwnd); // холст пересоздастся
    }
}

fn set_hover(hwnd: HWND, control: Option<Control>) {
    if with(|app| std::mem::replace(&mut app.hover, control) != control).unwrap_or(false) {
        redraw(hwnd);
    }
}

extern "system" fn wndproc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match message {
            // Убираем системную рамку, но оставляем тень и анимацию окна
            WM_NCCALCSIZE if wparam.0 != 0 => return LRESULT(0),
            WM_NCACTIVATE => return DefWindowProcW(hwnd, message, wparam, LPARAM(-1)),
            WM_NCHITTEST => {
                let mut at = POINT { x: lparam.0 as i16 as i32, y: (lparam.0 >> 16) as i16 as i32 };
                let _ = ScreenToClient(hwnd, &mut at);
                let (x, y) = (at.x as f32 / scale(hwnd), at.y as f32 / scale(hwnd));
                let hit = with(|app| app.at(x, y)).flatten().is_some();
                // За пустое место окно можно таскать
                return LRESULT(if hit || CLOSE.contains(x, y) { HTCLIENT } else { HTCAPTION } as isize);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                paint(hwnd);
                return LRESULT(0);
            }
            WM_DPICHANGED => {
                let r = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                redraw(hwnd);
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                let (x, y) = position(hwnd, lparam);
                set_hover(hwnd, with(|app| app.at(x, y)).flatten());
                let mut track =
                    TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut track);
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                set_hover(hwnd, None);
                return LRESULT(0);
            }
            WM_SETCURSOR if (lparam.0 & 0xffff) as u32 == HTCLIENT => {
                let hand = with(|app| matches!(app.hover, Some(Control::Main | Control::Folder | Control::Desktop))).unwrap_or(false);
                SetCursor(LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }).ok());
                return LRESULT(1);
            }
            WM_LBUTTONDOWN => {
                let (x, y) = position(hwnd, lparam);
                with(|app| {
                    app.pressed = app.at(x, y);
                    app.keyboard = false;
                });
                SetCapture(hwnd);
                redraw(hwnd);
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                let (x, y) = position(hwnd, lparam);
                let hit = with(|app| app.pressed.take().filter(|&pressed| app.at(x, y) == Some(pressed))).flatten();
                redraw(hwnd);
                if let Some(control) = hit {
                    activate(hwnd, control);
                }
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                // Удерживаемая клавиша не должна нажимать кнопки одну за другой
                let repeated = lparam.0 & (1 << 30) != 0;
                match VIRTUAL_KEY(wparam.0 as u16) {
                    VK_TAB => {
                        let back = GetKeyState(VK_SHIFT.0 as i32) < 0;
                        with(|app| app.next_focus(back));
                        redraw(hwnd);
                    }
                    VK_RETURN | VK_SPACE if !repeated => {
                        let control = with(|app| if app.area(app.focus).is_some() { app.focus } else { Control::Main });
                        activate(hwnd, control.unwrap_or(Control::Main));
                    }
                    VK_ESCAPE if !repeated => activate(hwnd, Control::Close),
                    _ => return DefWindowProcW(hwnd, message, wparam, lparam),
                }
                return LRESULT(0);
            }
            WM_TIMER => {
                let (before, more) = with(|app| (app.state, app.step())).unwrap_or((State::Working, true));
                if !more {
                    let _ = KillTimer(Some(hwnd), TIMER);
                }
                if before == State::Working && with(|app| app.state == State::Done).unwrap_or(false) && GetForegroundWindow() != hwnd {
                    // Человек ушёл в другое окно: значок на панели задач мигнёт
                    let flash = FLASHWINFO { cbSize: size_of::<FLASHWINFO>() as u32, hwnd, dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG, uCount: 3, dwTimeout: 0 };
                    let _ = FlashWindowEx(&flash);
                }
                // Открываем лаунчер один раз: если не вышло, окно покажет ошибку и дальше ждёт человека
                let leave = |app: &mut App| app.state == State::Done && app.done_for > GOODBYE && std::mem::take(&mut app.auto);
                if with(leave).unwrap_or(false) {
                    activate(hwnd, Control::Main);
                }
                redraw(hwnd);
                return LRESULT(0);
            }
            WM_DONE => {
                let fault = wparam.0.checked_sub(1).map(|i| FAULTS[i]);
                with(|app| {
                    app.focus = Control::Main;
                    match fault {
                        None => app.finished = true, // остальное доведёт step()
                        Some(fault) => {
                            app.state = State::Failed(fault);
                            app.progress = 0.0;
                        }
                    }
                });
                if fault.is_some() {
                    let _ = KillTimer(Some(hwnd), TIMER);
                }
                redraw(hwnd);
                return LRESULT(0);
            }
            // Прерывать установку на середине нельзя
            WM_CLOSE if with(|app| app.state == State::Working).unwrap_or(false) => return LRESULT(0),
            WM_DESTROY => {
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

/// Открывает окно и работает до его закрытия. `update` — обновление, начатое из лаунчера. Ошибка — окно создать не удалось.
pub fn run(update: bool) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
        let app = App::new(update)?;
        APP.with(|cell| *cell.borrow_mut() = Some(app));

        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hIcon: LoadIconW(Some(instance), windows::core::PCWSTR(1 as _))?,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("AsymptoteSetup"),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let title = HSTRING::from(texts().window);
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let hwnd = CreateWindowExW(Default::default(), class.lpszClassName, &title, style, CW_USEDEFAULT, 0, 100, 100, None, None, Some(instance), None)?;

        // Размер и середина экрана зависят от масштаба монитора, на котором окно открылось
        let scale = scale(hwnd);
        let (width, height) = ((W * scale).round() as i32, (H * scale).round() as i32);
        let mut info = windows::Win32::Graphics::Gdi::MONITORINFO { cbSize: size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32, ..Default::default() };
        let monitor = windows::Win32::Graphics::Gdi::MonitorFromWindow(hwnd, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST);
        let _ = windows::Win32::Graphics::Gdi::GetMonitorInfoW(monitor, &mut info);
        let work = info.rcWork;
        let (x, y) = ((work.left + work.right - width) / 2, (work.top + work.bottom - height) / 2);
        SetWindowPos(hwnd, None, x, y, width, height, SWP_NOZORDER | SWP_FRAMECHANGED)?;

        let corners = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const corners).cast(), size_of_val(&corners) as u32);
        let border = COLORREF(0x00302b26);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, (&raw const border).cast(), size_of_val(&border) as u32);

        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        if with(|app| app.auto).unwrap_or(false) {
            start(hwnd);
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        APP.with(|cell| cell.borrow_mut().take());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texts::{EN, RU};

    #[test]
    fn fonts_of_the_launcher_are_loaded() {
        assert!(Painter::new().unwrap().has_fonts());
    }

    #[test]
    fn every_text_fits() {
        let p = Painter::new().unwrap();
        let fits = |text: &str, style, width: f32| assert!(p.measure(text, style).unwrap() <= width, "{text}");
        for t in [&RU, &EN] {
            for fault in FAULTS {
                let (title, note) = t.fault(fault);
                fits(title, body(17.0, 600, 0), LEFT_WIDTH);
                fits(note, body(14.0, 400, 0), LEFT_WIDTH);
            }
            for (title, note) in [t.working, t.webview, (t.ready, t.both_shortcuts), (t.ready, t.menu_shortcut)] {
                fits(title, body(18.0, 600, 0), LEFT_WIDTH);
                fits(note, body(14.0, 400, 0), LEFT_WIDTH);
            }
            fits(t.one_folder, body(14.0, 400, 0), LEFT_WIDTH);
            fits(t.kept, body(15.0, 400, 0), LEFT_WIDTH);
            fits(t.desktop, body(16.0, 400, 0), DESKTOP_WIDTH - 28.0);
            for text in [t.upgrade, t.about, t.installed] {
                fits(&text.replace("{old}", "10.10.10").replace("{new}", "10.10.10"), body(16.0, 400, 0), W - 2.0 * PAD);
            }
            for text in [t.install, t.update, t.reinstall, t.installing, t.retry, t.launch] {
                fits(text, display(36.0, 560, 0), MAIN.w - 24.0);
            }
        }
    }
}
