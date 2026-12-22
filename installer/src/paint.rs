//! Рисование через Direct2D и DirectWrite, которые уже есть в Windows. Координаты в точках, не в пикселях экрана.

use windows::core::{Interface, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows_numerics::Vector2;

/// Цвета темы «Звезда» в офлайне (app/src/design/themes.ts). Установщик тему не меняет, поэтому они записаны здесь.
pub mod color {
    pub const TOP: u32 = 0x0e1b19;
    pub const BOTTOM: u32 = 0x060d0c;
    pub const INK: u32 = 0xe4efeb;
    pub const MUTED: u32 = 0xa3afab;
    pub const ACCENT: u32 = 0x8fd6c4;
    pub const DANGER: u32 = 0xf0765a;
    /// Акцент, разгоревшийся до света, и тёмные буквы на нём
    pub const LIGHT: u32 = 0xd3f5ea;
    pub const ON_ACCENT: u32 = 0x081211;
}

macro_rules! font {
    ($name:literal) => {
        include_bytes!(concat!("../../app/node_modules/@fontsource-variable/", $name))
    };
}
/// Шрифты лаунчера: кириллица и латиница лежат в разных файлах.
static DISPLAY: [&[u8]; 2] = [
    font!("sofia-sans-extra-condensed/files/sofia-sans-extra-condensed-cyrillic-wght-normal.woff2"),
    font!("sofia-sans-extra-condensed/files/sofia-sans-extra-condensed-latin-wght-normal.woff2"),
];
static BODY: [&[u8]; 2] =
    [font!("golos-text/files/golos-text-cyrillic-wght-normal.woff2"), font!("golos-text/files/golos-text-latin-wght-normal.woff2")];

#[derive(Clone, Copy)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    pub fn grow(&self, by: f32) -> Self {
        Self::new(self.x - by, self.y - by, self.w + 2.0 * by, self.h + 2.0 * by)
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }
}

struct Face {
    collection: IDWriteFontCollection,
    family: HSTRING,
}

/// Начертание: шрифт, размер, толщина.
#[derive(Clone, Copy)]
pub struct Style {
    pub display: bool,
    pub size: f32,
    pub weight: i32,
    pub color: u32,
    pub alpha: f32,
}

pub const fn body(size: f32, weight: i32, color: u32) -> Style {
    Style { display: false, size, weight, color, alpha: 1.0 }
}
pub const fn display(size: f32, weight: i32, color: u32) -> Style {
    Style { display: true, size, weight, color, alpha: 1.0 }
}

impl Style {
    pub const fn alpha(self, alpha: f32) -> Self {
        Self { alpha, ..self }
    }
}

pub struct Painter {
    factory: ID2D1Factory,
    write: IDWriteFactory,
    /// Кириллица и латиница. None — старая Windows не умеет эти шрифты, берём системные.
    display: Option<[Face; 2]>,
    body: Option<[Face; 2]>,
    target: Option<ID2D1HwndRenderTarget>,
}

fn rgba(hex: u32, a: f32) -> D2D1_COLOR_F {
    let part = |shift: u32| ((hex >> shift) & 255) as f32 / 255.0;
    D2D1_COLOR_F { r: part(16), g: part(8), b: part(0), a }
}

fn point(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn load(write: &IDWriteFactory5, loader: &IDWriteInMemoryFontFileLoader, data: &[u8]) -> Result<Face> {
    unsafe {
        let stream = write.UnpackFontFile(DWRITE_CONTAINER_TYPE_WOFF2, data.as_ptr().cast(), data.len() as u32)?;
        let size = stream.GetFileSize()?;
        let (mut start, mut context) = (std::ptr::null_mut(), std::ptr::null_mut());
        stream.ReadFileFragment(&mut start, 0, size, &mut context)?;
        // Владельца не указываем: DirectWrite скопирует данные себе.
        let file = loader.CreateInMemoryFontFileReference(write, start, size as u32, None);
        stream.ReleaseFileFragment(context);
        let builder = write.CreateFontSetBuilder()?;
        builder.AddFontFile(&file?)?;
        let collection = write.CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)?;
        let names = collection.GetFontFamily(0)?.GetFamilyNames()?;
        let mut name = vec![0u16; names.GetStringLength(0)? as usize + 1];
        names.GetString(0, &mut name)?;
        Ok(Face { collection: collection.cast()?, family: HSTRING::from_wide(&name[..name.len() - 1]) })
    }
}

impl Painter {
    pub fn new() -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            let fonts = || -> Result<([Face; 2], [Face; 2])> {
                let write: IDWriteFactory5 = write.cast()?;
                let loader = write.CreateInMemoryFontFileLoader()?;
                write.RegisterFontFileLoader(&loader)?;
                let pair = |data: [&[u8]; 2]| Ok::<_, windows::core::Error>([load(&write, &loader, data[0])?, load(&write, &loader, data[1])?]);
                Ok((pair(DISPLAY)?, pair(BODY)?))
            };
            let (display, body) = fonts().ok().unzip();
            Ok(Self { factory, write, display, body, target: None })
        }
    }

    #[cfg(test)]
    pub fn has_fonts(&self) -> bool {
        self.display.is_some()
    }

    /// Готовит холст под размер окна в пикселях.
    pub fn begin(&mut self, hwnd: HWND, width: u32, height: u32, dpi: f32) -> Result<()> {
        unsafe {
            if self.target.is_none() {
                let common = D2D1_RENDER_TARGET_PROPERTIES { dpiX: dpi, dpiY: dpi, ..Default::default() };
                let window = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: D2D_SIZE_U { width, height },
                    presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                };
                self.target = Some(self.factory.CreateHwndRenderTarget(&common, &window)?);
            }
            let target = self.target();
            target.SetDpi(dpi, dpi);
            let now = target.GetPixelSize();
            if (now.width, now.height) != (width, height) {
                target.Resize(&D2D_SIZE_U { width, height })?;
            }
            target.BeginDraw();
            Ok(())
        }
    }

    /// Ошибка здесь значит, что видеокарта сбросилась: холст создастся заново в следующем кадре.
    pub fn end(&mut self) -> Result<()> {
        let result = unsafe { self.target().EndDraw(None, None) };
        if result.is_err() {
            self.target = None;
        }
        result
    }

    fn target(&self) -> &ID2D1HwndRenderTarget {
        self.target.as_ref().expect("begin() is called first")
    }

    fn solid(&self, hex: u32, alpha: f32) -> Result<ID2D1SolidColorBrush> {
        unsafe { self.target().CreateSolidColorBrush(&rgba(hex, alpha), None) }
    }

    fn gradient(&self, from: Vector2, to: Vector2, stops: &[(f32, u32, f32)]) -> Result<ID2D1LinearGradientBrush> {
        let stops: Vec<_> = stops.iter().map(|&(position, hex, a)| D2D1_GRADIENT_STOP { position, color: rgba(hex, a) }).collect();
        unsafe {
            let collection = self.target().CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            let ends = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: from, endPoint: to };
            self.target().CreateLinearGradientBrush(&ends, None, &collection)
        }
    }

    pub fn background(&self, h: f32) -> Result<()> {
        let brush = self.gradient(point(0.0, 0.0), point(0.0, h), &[(0.0, color::TOP, 1.0), (1.0, color::BOTTOM, 1.0)])?;
        unsafe { self.target().FillRectangle(&Rect::new(0.0, 0.0, 4096.0, h).d2d(), &brush) };
        Ok(())
    }

    pub fn fill(&self, r: Rect, radius: f32, hex: u32, alpha: f32) -> Result<()> {
        let brush = self.solid(hex, alpha)?;
        unsafe { self.target().FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius }, &brush) };
        Ok(())
    }

    pub fn stroke(&self, r: Rect, radius: f32, hex: u32, alpha: f32, width: f32) -> Result<()> {
        let brush = self.solid(hex, alpha)?;
        let shape = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
        unsafe { self.target().DrawRoundedRectangle(&shape, &brush, width, None) };
        Ok(())
    }

    /// Цветное стекло, как у кнопки «Играть».
    pub fn glass(&self, r: Rect, radius: f32, strength: f32) -> Result<()> {
        let stops = [(0.0, color::ACCENT, 0.50 * strength), (1.0, color::ACCENT, 0.32 * strength)];
        let brush = self.gradient(point(0.0, r.y), point(0.0, r.y + r.h), &stops)?;
        unsafe { self.target().FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius }, &brush) };
        self.stroke(r.grow(-0.5), radius, color::ACCENT, 0.75 * strength, 1.0)?;
        self.line((r.x + radius, r.y + 1.5), (r.x + r.w - radius, r.y + 1.5), color::INK, 0.35 * strength, 1.0)
    }

    /// Рисует только внутри `r`.
    pub fn inside(&self, r: Rect, draw: impl FnOnce() -> Result<()>) -> Result<()> {
        unsafe { self.target().PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_ALIASED) };
        let result = draw();
        unsafe { self.target().PopAxisAlignedClip() };
        result
    }

    /// Сплошной свет, которым наполняется кнопка.
    pub fn lit(&self, r: Rect, radius: f32, bright: f32) -> Result<()> {
        let stops = [(0.0, color::LIGHT, 1.0), (1.0, color::ACCENT, 1.0)];
        let brush = self.gradient(point(0.0, r.y - r.h * bright), point(0.0, r.y + r.h), &stops)?;
        unsafe { self.target().FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius }, &brush) };
        Ok(())
    }

    /// Сияние вокруг: чем дальше, тем слабее.
    pub fn glow(&self, r: Rect, radius: f32, strength: f32) -> Result<()> {
        for i in 1..=12 {
            let far = i as f32 * 1.8;
            self.stroke(r.grow(far), radius + far, color::ACCENT, 0.20 * strength * (1.0 - i as f32 / 13.0).powi(2), 1.9)?;
        }
        Ok(())
    }

    pub fn line(&self, from: (f32, f32), to: (f32, f32), hex: u32, alpha: f32, width: f32) -> Result<()> {
        let brush = self.solid(hex, alpha)?;
        unsafe { self.target().DrawLine(point(from.0, from.1), point(to.0, to.1), &brush, width, None) };
        Ok(())
    }

    /// Кривая слева направо; `light` задаёт яркость вдоль неё (0..1), поэтому свет может по ней течь.
    pub fn curve(&self, w: f32, y: impl Fn(f32) -> f32, light: impl Fn(f32) -> f32, hex: u32) -> Result<()> {
        const STOPS: usize = 48;
        unsafe {
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(point(-4.0, y(-4.0)), D2D1_FIGURE_BEGIN_HOLLOW);
            let points: Vec<_> = (0..=(w as i32 + 8) / 3).map(|i| i as f32 * 3.0 - 1.0).map(|x| point(x, y(x))).collect();
            sink.AddLines(&points);
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            for (width, strength) in [(7.0, 0.10), (1.8, 1.0)] {
                let stops: Vec<_> = (0..=STOPS).map(|i| i as f32 / STOPS as f32).map(|at| (at, hex, light(at) * strength)).collect();
                let brush = self.gradient(point(0.0, 0.0), point(w, 0.0), &stops)?;
                self.target().DrawGeometry(&path, &brush, width, None);
            }
        }
        Ok(())
    }

    fn layout(&self, text: &str, style: Style, width: f32) -> Result<IDWriteTextLayout> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let faces = if style.display { &self.display } else { &self.body };
        let spare = HSTRING::from(if style.display { "Bahnschrift Condensed" } else { "Segoe UI" });
        unsafe {
            let (collection, family) = match faces {
                Some([cyrillic, _]) => (Some(&cyrillic.collection), &cyrillic.family),
                None => (None, &spare),
            };
            let format = self.write.CreateTextFormat(
                family,
                collection,
                DWRITE_FONT_WEIGHT(style.weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                style.size,
                windows::core::w!("ru"),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            // Длинный путь сокращаем в середине: видно и диск, и конец
            let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: '\\' as u32, delimiterCount: 1 };
            format.SetTrimming(&trimming, &self.write.CreateEllipsisTrimmingSign(&format)?)?;
            let layout = self.write.CreateTextLayout(&wide, &format, width, 200.0)?;
            if let Some([_, latin]) = faces {
                let is_latin = |c: u16| c < 0x400;
                let mut from = 0;
                while from < wide.len() {
                    let run = wide[from..].iter().take_while(|&&c| is_latin(c) == is_latin(wide[from])).count();
                    if is_latin(wide[from]) {
                        let range = DWRITE_TEXT_RANGE { startPosition: from as u32, length: run as u32 };
                        layout.SetFontCollection(&latin.collection, range)?;
                        layout.SetFontFamilyName(PCWSTR(latin.family.as_ptr()), range)?;
                    }
                    from += run;
                }
            }
            Ok(layout)
        }
    }

    /// Рисует строку: `y` — базовая линия букв. Возвращает ширину.
    pub fn text(&self, text: &str, x: f32, y: f32, width: f32, style: Style) -> Result<f32> {
        let layout = self.layout(text, style, width)?;
        let brush = self.solid(style.color, style.alpha)?;
        unsafe {
            let mut lines = [DWRITE_LINE_METRICS::default()];
            let mut count = 0;
            layout.GetLineMetrics(Some(&mut lines), &mut count)?;
            self.target().DrawTextLayout(point(x, y - lines[0].baseline), &layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
        Self::width(&layout)
    }

    pub fn centered(&self, text: &str, r: Rect, baseline: f32, style: Style) -> Result<()> {
        let width = self.measure(text, style)?;
        self.text(text, r.x + (r.w - width) / 2.0, baseline, r.w, style)?;
        Ok(())
    }

    pub fn measure(&self, text: &str, style: Style) -> Result<f32> {
        Self::width(&self.layout(text, style, 4000.0)?)
    }

    fn width(layout: &IDWriteTextLayout) -> Result<f32> {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics)? };
        Ok(metrics.width)
    }
}
