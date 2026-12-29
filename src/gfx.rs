//! Disegno con Direct2D/DirectWrite su una swapchain DXGI.
use crate::image_data::ImageData;
use crate::util::wide;
use std::collections::HashMap;
use windows::core::{w, Interface, Result, BOOL, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn r(&self) -> f32 {
        self.x + self.w
    }
    pub fn b(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.r() && y >= self.y && y < self.b()
    }
    pub fn inset(&self, dx: f32, dy: f32) -> Rect {
        rect(self.x + dx, self.y + dy, (self.w - 2.0 * dx).max(0.0), (self.h - 2.0 * dy).max(0.0))
    }
    pub fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.r(), bottom: self.b() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub f32, pub f32, pub f32, pub f32);

pub const fn rgb(h: u32) -> Color {
    rgba(h, 1.0)
}
pub const fn rgba(h: u32, a: f32) -> Color {
    Color((h >> 16 & 255) as f32 / 255.0, (h >> 8 & 255) as f32 / 255.0, (h & 255) as f32 / 255.0, a)
}
impl Color {
    pub fn a(self, a: f32) -> Color {
        Color(self.0, self.1, self.2, self.3 * a)
    }
    pub fn mix(self, o: Color, t: f32) -> Color {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Color(m(self.0, o.0), m(self.1, o.1), m(self.2, o.2), m(self.3, o.3))
    }
    pub fn f(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F { r: self.0, g: self.1, b: self.2, a: self.3 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Al {
    L,
    C,
    R,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Family {
    Ui,
    Icon,
    Mono,
}

/// Stile di testo: dimensione in decimi di DIP, peso.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ts(pub u16, pub u16);
pub const SMALL: Ts = Ts(120, 400);
pub const BODY: Ts = Ts(130, 400);
pub const STRONG: Ts = Ts(130, 600);
pub const TITLE: Ts = Ts(200, 600);

pub struct Gfx {
    pub d3d: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    pub video: bool,
    pub dc: ID2D1DeviceContext,
    pub dw: IDWriteFactory,
    pub scale: f32,
    pub size: (u32, u32),
    /// Finestra coperta o ridotta: Present non attende più il monitor.
    pub hidden: std::cell::Cell<bool>,
    swap: IDXGISwapChain1,
    target: Option<ID2D1Bitmap1>,
    brush: ID2D1SolidColorBrush,
    formats: HashMap<(Family, Ts, Al, bool), IDWriteTextFormat>,
    families: [Vec<u16>; 3],
    /// Scritte più larghe del loro spazio, per le prove automatiche.
    #[cfg(feature = "testkit")]
    pub cut: std::collections::BTreeSet<String>,
}

pub fn dwrite() -> Result<IDWriteFactory> {
    unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }
}

pub fn pick_family(dw: &IDWriteFactory, names: &[&str]) -> Vec<u16> {
    unsafe {
        let mut col: Option<IDWriteFontCollection> = None;
        let _ = dw.GetSystemFontCollection(&mut col, false);
        if let Some(col) = col {
            for n in names {
                let (mut i, mut ok) = (0, BOOL(0));
                let nw = wide(n);
                if col.FindFamilyName(PCWSTR(nw.as_ptr()), &mut i, &mut ok).is_ok() && ok.as_bool() {
                    return nw;
                }
            }
        }
        wide(names[names.len() - 1])
    }
}

const FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;

impl Gfx {
    pub fn new(hwnd: HWND, scale: f32, size: (u32, u32)) -> Result<Gfx> {
        unsafe {
            let base = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            let make = |drv, flags| -> Result<(ID3D11Device, ID3D11DeviceContext)> {
                let (mut d, mut c) = (None, None);
                D3D11CreateDevice(None, drv, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut d), None, Some(&mut c))?;
                Ok((d.unwrap(), c.unwrap()))
            };
            let mut video = true;
            let (d3d, ctx) = make(D3D_DRIVER_TYPE_HARDWARE, base | D3D11_CREATE_DEVICE_VIDEO_SUPPORT)
                .or_else(|_| {
                    video = false;
                    make(D3D_DRIVER_TYPE_HARDWARE, base)
                })
                .or_else(|_| make(D3D_DRIVER_TYPE_WARP, base))?;
            // Media Foundation usa lo stesso dispositivo dai suoi thread.
            if let Ok(mt) = ctx.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            }
            let dxgi: IDXGIDevice1 = d3d.cast()?;
            let _ = dxgi.SetMaximumFrameLatency(1);
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let mut desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: size.0.max(8),
                Height: size.1.max(8),
                Format: FORMAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_NONE,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                ..Default::default()
            };
            let swap = factory.CreateSwapChainForHwnd(&d3d, hwnd, &desc, None, None).or_else(|_| {
                desc.Scaling = DXGI_SCALING_STRETCH;
                desc.AlphaMode = DXGI_ALPHA_MODE_UNSPECIFIED;
                factory.CreateSwapChainForHwnd(&d3d, hwnd, &desc, None, None)
            })?;
            let _ = factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES);
            let f: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_MULTI_THREADED, None)?;
            let dc = f.CreateDevice(&dxgi)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetUnitMode(D2D1_UNIT_MODE_DIPS);
            // La swapchain è opaca, ma il testo passa anche sopra le foto: niente frange colorate.
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = dc.CreateSolidColorBrush(&rgb(0xffffff).f(), None)?;
            let dw = dwrite()?;
            let families = [
                pick_family(&dw, &["Segoe UI Variable Text", "Segoe UI", "Inter", "Arial"]),
                pick_family(&dw, &["Segoe Fluent Icons", "Segoe MDL2 Assets"]),
                pick_family(&dw, &["Cascadia Mono", "Consolas", "JetBrains Mono", "Courier New"]),
            ];
            let mut g = Gfx { d3d, ctx, video, dc, dw, scale, size, hidden: Default::default(), swap, target: None, brush, formats: HashMap::new(), families, #[cfg(feature = "testkit")] cut: Default::default() };
            g.make_target()?;
            Ok(g)
        }
    }

    unsafe fn make_target(&mut self) -> Result<()> {
        let surf: IDXGISurface = self.swap.GetBuffer(0)?;
        let dpi = 96.0 * self.scale;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: FORMAT, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: dpi,
            dpiY: dpi,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        self.dc.SetDpi(dpi, dpi);
        self.target = Some(self.dc.CreateBitmapFromDxgiSurface(&surf, Some(&props))?);
        Ok(())
    }

    pub fn resize(&mut self, size: (u32, u32), scale: f32) -> Result<()> {
        let size = (size.0.max(8), size.1.max(8));
        if size == self.size && scale == self.scale {
            return Ok(());
        }
        self.size = size;
        self.scale = scale;
        unsafe {
            self.dc.SetTarget(None);
            self.target = None;
            self.swap.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
            self.make_target()
        }
    }

    pub fn view(&self) -> Rect {
        rect(0.0, 0.0, self.size.0 as f32 / self.scale, self.size.1 as f32 / self.scale)
    }

    pub fn begin(&self, bg: Color) {
        unsafe {
            if let Some(t) = &self.target {
                self.dc.SetTarget(t);
            }
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.Clear(Some(&bg.f()));
        }
    }

    /// Errore = dispositivo grafico perso (aggiornamento driver, sospensione...).
    pub fn end(&self) -> Result<()> {
        unsafe {
            self.dc.EndDraw(None, None)?;
            let r = self.swap.Present(1, DXGI_PRESENT(0));
            self.hidden.set(r == DXGI_STATUS_OCCLUDED);
            r.ok()
        }
    }


    pub fn upload(&self, im: &ImageData) -> Result<ID2D1Bitmap1> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: FORMAT, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        if im.w == 0 || im.h == 0 || im.px.len() < im.w as usize * im.h as usize * 4 {
            return Err(E_INVALIDARG.into());
        }
        unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width: im.w, height: im.h }, Some(im.px.as_ptr() as _), im.w * 4, &props) }
    }

    fn col(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&c.f()) };
        &self.brush
    }

    pub fn brush(&self, c: Color) -> Result<ID2D1SolidColorBrush> {
        unsafe { self.dc.CreateSolidColorBrush(&c.f(), None) }
    }

    pub fn fill(&self, r: Rect, c: Color) {
        unsafe { self.dc.FillRectangle(&r.d2d(), self.col(c)) }
    }

    pub fn round(&self, r: Rect, rad: f32, c: Color) {
        let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: rad, radiusY: rad };
        unsafe { self.dc.FillRoundedRectangle(&rr, self.col(c)) }
    }

    /// Contorno di un pixel, disegnato all'interno.
    pub fn border(&self, r: Rect, rad: f32, c: Color) {
        let r = r.inset(0.5, 0.5);
        let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: rad, radiusY: rad };
        unsafe { self.dc.DrawRoundedRectangle(&rr, self.col(c), 1.0, None) }
    }

    pub fn circle(&self, x: f32, y: f32, r: f32, c: Color) {
        let e = D2D1_ELLIPSE { point: Vector2::new(x, y), radiusX: r, radiusY: r };
        unsafe { self.dc.FillEllipse(&e, self.col(c)) }
    }


    pub fn polygon(&self, pts: &[(f32, f32)], c: Color) {
        unsafe {
            let Ok(f) = self.dc.GetFactory() else { return };
            let Ok(g) = f.CreatePathGeometry() else { return };
            let Ok(s) = g.Open() else { return };
            let v = |p: (f32, f32)| Vector2::new(p.0, p.1);
            s.BeginFigure(v(pts[0]), D2D1_FIGURE_BEGIN_FILLED);
            for p in &pts[1..] {
                s.AddLine(v(*p));
            }
            s.EndFigure(D2D1_FIGURE_END_CLOSED);
            if s.Close().is_ok() {
                self.dc.FillGeometry(&g, self.col(c), None);
            }
        }
    }

    /// Ombra morbida sotto menu e pannelli.
    pub fn shadow(&self, r: Rect, rad: f32) {
        for i in 1..=8 {
            let k = i as f32 * 2.0;
            self.round(rect(r.x - k, r.y - k + 4.0, r.w + 2.0 * k, r.h + 2.0 * k), rad + k, rgba(0, 0.045));
        }
    }

    pub fn image(&self, b: &ID2D1Bitmap1, dst: Rect, opacity: f32, smooth: bool) {
        let m = if smooth { D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC } else { D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR };
        unsafe { self.dc.DrawBitmap(b, Some(&dst.d2d()), opacity, m, None, None) }
    }

    pub fn clip(&self, r: Rect) {
        unsafe { self.dc.PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_ALIASED) }
    }

    pub fn unclip(&self) {
        unsafe { self.dc.PopAxisAlignedClip() }
    }

    fn format(&mut self, f: Family, ts: Ts, al: Al, wrap: bool) -> Option<IDWriteTextFormat> {
        if let Some(x) = self.formats.get(&(f, ts, al, wrap)) {
            return Some(x.clone());
        }
        unsafe {
            let t = self
                .dw
                .CreateTextFormat(
                    PCWSTR(self.families[f as usize].as_ptr()),
                    None,
                    DWRITE_FONT_WEIGHT(ts.1 as i32),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    ts.0 as f32 / 10.0,
                    w!("it-IT"),
                )
                .ok()?;
            let _ = t.SetTextAlignment(match al {
                Al::L => DWRITE_TEXT_ALIGNMENT_LEADING,
                Al::C => DWRITE_TEXT_ALIGNMENT_CENTER,
                Al::R => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            if wrap {
                // I percorsi lunghi vanno a capo anche a metà parola.
                let _ = t.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK);
            } else {
                let _ = t.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = t.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                if f == Family::Ui {
                    let sign = self.dw.CreateEllipsisTrimmingSign(&t).ok();
                    let tr = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
                    let _ = t.SetTrimming(&tr, sign.as_ref());
                }
            }
            self.formats.insert((f, ts, al, wrap), t.clone());
            Some(t)
        }
    }

    fn draw_text(&mut self, f: Family, r: Rect, s: &str, ts: Ts, al: Al, wrap: bool, c: Color) {
        let Some(t) = self.format(f, ts, al, wrap) else { return };
        let u: Vec<u16> = s.encode_utf16().collect();
        let o = if f == Family::Icon { D2D1_DRAW_TEXT_OPTIONS_NONE } else { D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT };
        unsafe { self.dc.DrawText(&u, &t, &r.d2d(), self.col(c), o, DWRITE_MEASURING_MODE_NATURAL) }
    }

    /// Una riga, centrata in verticale, con i puntini se non ci sta.
    pub fn text(&mut self, r: Rect, s: &str, ts: Ts, al: Al, c: Color) {
        #[cfg(feature = "testkit")]
        {
            let w = self.measure(s, ts);
            if w > r.w + 0.5 {
                self.cut.insert(format!("{s:?} ({w:.0} su {:.0})", r.w));
            }
        }
        self.draw_text(Family::Ui, r, s, ts, al, false, c)
    }

    pub fn para(&mut self, r: Rect, s: &str, ts: Ts, al: Al, c: Color) {
        self.draw_text(Family::Ui, r, s, ts, al, true, c)
    }

    pub fn icon(&mut self, r: Rect, glyph: char, size: f32, c: Color) {
        self.draw_text(Family::Icon, r, &glyph.to_string(), Ts((size * 10.0) as u16, 400), Al::C, false, c)
    }

    pub fn layout(&mut self, s: &str, ts: Ts, mono: bool, w: f32) -> Option<IDWriteTextLayout> {
        let f = self.format(if mono { Family::Mono } else { Family::Ui }, ts, Al::L, true)?;
        let u: Vec<u16> = s.encode_utf16().collect();
        unsafe { self.dw.CreateTextLayout(&u, &f, w.max(1.0), 1e6).ok() }
    }

    pub fn draw_layout(&self, l: &IDWriteTextLayout, x: f32, y: f32, c: Color) {
        unsafe { self.dc.DrawTextLayout(Vector2::new(x, y), l, self.col(c), D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT) }
    }

    /// Larghezza (con wrap: altezza) del testo.
    pub fn measure(&mut self, s: &str, ts: Ts) -> f32 {
        self.layout(s, ts, false, 1e5).map(|l| metrics(&l).0).unwrap_or(0.0)
    }

    pub fn para_height(&mut self, s: &str, ts: Ts, w: f32) -> f32 {
        self.layout(s, ts, false, w).map(|l| metrics(&l).1).unwrap_or(0.0)
    }

    /// Copia ciò che è stato disegnato (solo per i test).
    #[cfg(feature = "testkit")]
    pub fn capture(&self) -> Result<ImageData> {
        unsafe {
            let src: ID3D11Texture2D = self.swap.GetBuffer(0)?;
            let mut d = D3D11_TEXTURE2D_DESC::default();
            src.GetDesc(&mut d);
            d.Usage = D3D11_USAGE_STAGING;
            d.BindFlags = 0;
            d.MiscFlags = 0;
            d.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut t = None;
            self.d3d.CreateTexture2D(&d, None, Some(&mut t))?;
            let t = t.unwrap();
            self.ctx.CopyResource(&t, &src);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&t, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let mut px = Vec::with_capacity((d.Width * d.Height * 4) as usize);
            for y in 0..d.Height {
                px.extend_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add((y * m.RowPitch) as usize), d.Width as usize * 4));
            }
            self.ctx.Unmap(&t, 0);
            Ok(ImageData { w: d.Width, h: d.Height, fw: d.Width, fh: d.Height, px, pages: 1 })
        }
    }
}

pub fn metrics(l: &IDWriteTextLayout) -> (f32, f32) {
    let mut m = DWRITE_TEXT_METRICS::default();
    unsafe {
        let _ = l.GetMetrics(&mut m);
    }
    (m.widthIncludingTrailingWhitespace, m.height)
}
