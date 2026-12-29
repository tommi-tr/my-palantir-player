//! Riproduzione di audio e video. Motore principale: Media Foundation (Windows, accelerato
//! dalla scheda video). Riserva: libmpv, se presente accanto all'exe, per i formati che
//! Windows non sa leggere (HEVC senza estensione, FLV, vecchi AVI...).
use crate::gfx::Gfx;
use crate::image_data::ImageData;
use crate::util::{wake, wide, Agile};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;
use std::sync::OnceLock;
use windows::core::{implement, Interface, Result, BSTR, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Media::MediaFoundation::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Status {
    Loading,
    /// Dimensioni del video, oppure None se c'è solo audio.
    Ready(Option<(u32, u32)>),
    Failed,
}

pub trait Player {
    fn status(&mut self) -> Status;
    fn play(&mut self);
    fn pause(&mut self);
    fn paused(&self) -> bool;
    fn ended(&self) -> bool;
    fn seek(&mut self, t: f64);
    fn pos(&self) -> f64;
    fn dur(&self) -> f64;
    fn volume(&mut self, v: f32, muted: bool);
    fn rate(&mut self, r: f64);
    fn looping(&mut self, on: bool);
    /// Fotogramma corrente. `size` è lo spazio disponibile in pixel; `full` chiede tutti quelli
    /// del video anche quando sono più dello schermo.
    fn frame(&mut self, g: &Gfx, size: (u32, u32), full: bool) -> Option<ID2D1Bitmap1>;
    /// Quarti di giro in senso orario da dare al fotogramma per vederlo dritto. Le dimensioni in `status` ne tengono già conto.
    fn turn(&self) -> u8 {
        0
    }
    fn name(&self) -> &'static str;
    /// Fotogrammi saltati, per le prove automatiche.
    #[cfg(feature = "testkit")]
    fn dropped(&self) -> i64;
    /// Se si sente anche l'audio, per le prove automatiche.
    #[cfg(feature = "testkit")]
    fn sound(&self) -> bool;
}

pub fn open(path: &Path, ext: &str, video: bool, g: &Gfx) -> std::result::Result<Box<dyn Player>, String> {
    // Contenitori che Media Foundation non conosce affatto.
    let direct = matches!(ext, "flv" | "ogv" | "vob" | "rmvb" | "mxf" | "f4v" | "divx" | "ape" | "mka" | "oga" | "opus" | "ogg");
    if direct {
        if let Some(p) = Mpv::open(path, video) {
            return Ok(Box::new(p));
        }
    }
    MfPlayer::open(path, g).map(|p| Box::new(p) as Box<dyn Player>).or_else(|e| fallback(path, video).ok_or(e.message()))
}

pub fn fallback(path: &Path, video: bool) -> Option<Box<dyn Player>> {
    Mpv::open(path, video).map(|p| Box::new(p) as Box<dyn Player>)
}

// ---------------------------------------------------------------- Media Foundation

#[implement(IMFMediaEngineNotify)]
struct Notify;

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, _event: u32, _p1: usize, _p2: u32) -> Result<()> {
        wake();
        Ok(())
    }
}

struct MfPlayer {
    eng: IMFMediaEngineEx,
    tex: Option<(ID3D11Texture2D, ID2D1Bitmap1, (u32, u32))>,
    soft: Option<(IWICBitmap, (u32, u32))>,
    last: Option<ID2D1Bitmap1>,
    gpu: bool,
    shown: (u32, u32),
}

impl MfPlayer {
    fn open(path: &Path, g: &Gfx) -> Result<MfPlayer> {
        static START: OnceLock<bool> = OnceLock::new();
        unsafe {
            if !*START.get_or_init(|| MFStartup(MF_VERSION, MFSTARTUP_LITE).is_ok()) {
                return Err(MF_E_PLATFORM_NOT_INITIALIZED.into());
            }
            let mut a = None;
            MFCreateAttributes(&mut a, 4)?;
            let a = a.unwrap();
            let n: IMFMediaEngineNotify = Notify.into();
            a.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &n)?;
            a.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
            let mut gpu = false;
            if g.video {
                let (mut tok, mut m) = (0, None);
                MFCreateDXGIDeviceManager(&mut tok, &mut m)?;
                let m = m.unwrap();
                if m.ResetDevice(&g.d3d, tok).is_ok() {
                    a.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &m)?;
                    gpu = true;
                }
            }
            let f: IMFMediaEngineClassFactory = crate::util::create(&CLSID_MFMediaEngineClassFactory)?;
            let eng: IMFMediaEngineEx = f.CreateInstance(0, &a)?.cast()?;
            let me = MfPlayer { eng, tex: None, soft: None, last: None, gpu, shown: (0, 0) };
            // Flusso aperto da noi: nei percorsi possono esserci '#', '%' e altri segni che un URL interpreta.
            let p = path.to_string_lossy();
            let bs = MFCreateFile(MF_ACCESSMODE_READ, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_FILEFLAGS_NONE, PCWSTR(wide(&p).as_ptr()))?;
            me.eng.SetPreload(MF_MEDIA_ENGINE_PRELOAD_AUTOMATIC)?;
            me.eng.SetSourceFromByteStream(&bs, &BSTR::from(&*p))?;
            Ok(me)
        }
    }

    fn draw(&mut self, g: &Gfx, sz: (u32, u32)) -> Result<()> {
        let dst = RECT { left: 0, top: 0, right: sz.0 as i32, bottom: sz.1 as i32 };
        unsafe {
            if self.gpu {
                if self.tex.as_ref().map(|t| t.2) != Some(sz) {
                    let d = D3D11_TEXTURE2D_DESC {
                        Width: sz.0,
                        Height: sz.1,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Usage: D3D11_USAGE_DEFAULT,
                        BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
                        ..Default::default()
                    };
                    let mut t = None;
                    g.d3d.CreateTexture2D(&d, None, Some(&mut t))?;
                    let t = t.unwrap();
                    let props = D2D1_BITMAP_PROPERTIES1 {
                        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                        dpiX: 96.0,
                        dpiY: 96.0,
                        ..Default::default()
                    };
                    let b = g.dc.CreateBitmapFromDxgiSurface(&t.cast::<IDXGISurface>()?, Some(&props))?;
                    self.tex = Some((t, b, sz));
                }
                let t = self.tex.as_ref().unwrap();
                self.eng.TransferVideoFrame(&t.0, None, &dst, None)?;
                self.last = Some(t.1.clone());
            } else {
                if self.soft.as_ref().map(|s| s.1) != Some(sz) {
                    let f: IWICImagingFactory = crate::util::create(&CLSID_WICImagingFactory)?;
                    self.soft = Some((f.CreateBitmap(sz.0, sz.1, &GUID_WICPixelFormat32bppBGR, WICBitmapCacheOnLoad)?, sz));
                }
                let b = &self.soft.as_ref().unwrap().0;
                self.eng.TransferVideoFrame(b, None, &dst, None)?;
                let mut px = vec![0u8; (sz.0 * sz.1 * 4) as usize];
                b.CopyPixels(std::ptr::null(), sz.0 * 4, &mut px)?;
                px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
                self.last = Some(g.upload(&ImageData { w: sz.0, h: sz.1, fw: sz.0, fh: sz.1, px, pages: 1 })?);
            }
        }
        Ok(())
    }
}

impl Player for MfPlayer {
    fn status(&mut self) -> Status {
        unsafe {
            if self.eng.GetError().is_ok_and(|e| e.GetErrorCode() != 0) {
                return Status::Failed;
            }
            if self.eng.GetReadyState() < MF_MEDIA_ENGINE_READY_HAVE_METADATA.0 as u16 {
                return Status::Loading;
            }
            let (mut w, mut h) = (0, 0);
            if self.eng.HasVideo().as_bool() && self.eng.GetNativeVideoSize(Some(&mut w), Some(&mut h)).is_ok() && w > 0 && h > 0 {
                Status::Ready(Some((w, h)))
            } else {
                Status::Ready(None)
            }
        }
    }
    fn play(&mut self) {
        unsafe {
            if self.ended() {
                let _ = self.eng.SetCurrentTime(0.0);
            }
            let _ = self.eng.Play();
        }
    }
    fn pause(&mut self) {
        unsafe {
            let _ = self.eng.Pause();
        }
    }
    fn paused(&self) -> bool {
        unsafe { self.eng.IsPaused().as_bool() }
    }
    fn ended(&self) -> bool {
        unsafe { self.eng.IsEnded().as_bool() }
    }
    fn seek(&mut self, t: f64) {
        unsafe {
            let _ = self.eng.SetCurrentTime(t.clamp(0.0, self.dur().max(0.0)));
        }
    }
    fn pos(&self) -> f64 {
        unsafe { self.eng.GetCurrentTime() }
    }
    fn dur(&self) -> f64 {
        let d = unsafe { self.eng.GetDuration() };
        if d.is_finite() { d } else { 0.0 }
    }
    fn volume(&mut self, v: f32, muted: bool) {
        unsafe {
            let _ = self.eng.SetVolume(v as f64);
            let _ = self.eng.SetMuted(muted);
        }
    }
    fn rate(&mut self, r: f64) {
        unsafe {
            let _ = self.eng.SetDefaultPlaybackRate(r);
            let _ = self.eng.SetPlaybackRate(r);
        }
    }
    fn looping(&mut self, on: bool) {
        unsafe {
            let _ = self.eng.SetLoop(on);
        }
    }
    fn frame(&mut self, g: &Gfx, size: (u32, u32), full: bool) -> Option<ID2D1Bitmap1> {
        if let Status::Ready(Some(n)) = self.status() {
            let sz = if full { n } else { crate::image_data::fit(n.0, n.1, (size.0.max(64), size.1.max(64))) };
            let resized = self.last.is_some() && self.shown != sz;
            if unsafe { self.eng.OnVideoStreamTick() }.is_ok() || resized {
                self.shown = sz;
                let _ = self.draw(g, sz);
            }
        }
        self.last.clone()
    }
    fn name(&self) -> &'static str {
        "Media Foundation"
    }
    #[cfg(feature = "testkit")]
    fn sound(&self) -> bool {
        unsafe { self.eng.HasAudio().as_bool() }
    }
    #[cfg(feature = "testkit")]
    fn dropped(&self) -> i64 {
        unsafe { self.eng.GetStatistics(MF_MEDIA_ENGINE_STATISTIC_FRAMES_DROPPED) }.ok().and_then(|v| i64::try_from(&v).ok()).unwrap_or(-1)
    }
}

impl Drop for MfPlayer {
    fn drop(&mut self) {
        // La chiusura può richiedere decine di millisecondi: non deve frenare lo scorrimento.
        let e = Agile(self.eng.clone());
        std::thread::spawn(move || {
            let e = e;
            unsafe {
                let _ = e.0.Shutdown();
            }
        });
    }
}

// ---------------------------------------------------------------- libmpv

type H = *mut c_void;

#[repr(C)]
struct Param {
    kind: c_int,
    data: *mut c_void,
}

struct Api {
    create: unsafe extern "C" fn() -> H,
    init: unsafe extern "C" fn(H) -> c_int,
    destroy: unsafe extern "C" fn(H),
    set_opt: unsafe extern "C" fn(H, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(H, *const *const c_char) -> c_int,
    get: unsafe extern "C" fn(H, *const c_char, c_int, *mut c_void) -> c_int,
    set: unsafe extern "C" fn(H, *const c_char, c_int, *mut c_void) -> c_int,
    wait: unsafe extern "C" fn(H, f64) -> *const Event,
    wakeup: unsafe extern "C" fn(H, Option<unsafe extern "C" fn(H)>, H),
    rc_create: unsafe extern "C" fn(*mut H, H, *mut Param) -> c_int,
    rc_render: unsafe extern "C" fn(H, *mut Param) -> c_int,
    rc_update: unsafe extern "C" fn(H) -> u64,
    rc_callback: unsafe extern "C" fn(H, Option<unsafe extern "C" fn(H)>, H),
    rc_free: unsafe extern "C" fn(H),
}

#[repr(C)]
struct Event {
    id: c_int,
    error: c_int,
    reply: u64,
    data: *const EndFile,
}
#[repr(C)]
struct EndFile {
    reason: c_int,
    error: c_int,
}

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        // Solo dalla cartella del programma: mai da quella dei file aperti.
        let dll = std::env::current_exe().ok()?.parent()?.join("libmpv-2.dll");
        let l = Box::leak(Box::new(libloading::Library::new(dll).ok()?));
        macro_rules! f {
            ($n:literal) => {
                *l.get($n).ok()?
            };
        }
        Some(Api {
            create: f!(b"mpv_create\0"),
            init: f!(b"mpv_initialize\0"),
            destroy: f!(b"mpv_terminate_destroy\0"),
            set_opt: f!(b"mpv_set_option_string\0"),
            command: f!(b"mpv_command\0"),
            get: f!(b"mpv_get_property\0"),
            set: f!(b"mpv_set_property\0"),
            wait: f!(b"mpv_wait_event\0"),
            wakeup: f!(b"mpv_set_wakeup_callback\0"),
            rc_create: f!(b"mpv_render_context_create\0"),
            rc_render: f!(b"mpv_render_context_render\0"),
            rc_update: f!(b"mpv_render_context_update\0"),
            rc_callback: f!(b"mpv_render_context_set_update_callback\0"),
            rc_free: f!(b"mpv_render_context_free\0"),
        })
    })
    .as_ref()
}

unsafe extern "C" fn on_wake(_: H) {
    wake();
}

const FLAG: c_int = 3;
const INT: c_int = 4;
const DOUBLE: c_int = 5;

struct Mpv {
    a: &'static Api,
    h: H,
    rc: H,
    st: Status,
    video: bool,
    last: Option<(ID2D1Bitmap1, (u32, u32))>,
}

impl Mpv {
    fn open(path: &Path, video: bool) -> Option<Mpv> {
        let a = api()?;
        unsafe {
            let h = (a.create)();
            if h.is_null() {
                return None;
            }
            let mut m = Mpv { a, h, rc: std::ptr::null_mut(), st: Status::Loading, video, last: None };
            let cfg: [(&CStr, &CStr); 15] = [
                // Disegnando in memoria mpv sbaglia i video girati: l'orientamento lo applichiamo noi (`turn`).
                (c"video-rotate", c"no"),
                // Se il computer non tiene il passo si salta un fotogramma, senza perdere il sonoro.
                (c"framedrop", c"decoder+vo"),
                (c"zimg-scaler", c"bilinear"),
                (c"zimg-dither", c"no"),
                // Senza una scheda audio il video deve comunque scorrere.
                (c"audio-fallback-to-null", c"yes"),
                (c"vo", c"libmpv"),
                (c"hwdec", c"auto-copy-safe"),
                (c"keep-open", c"yes"),
                (c"pause", c"yes"),
                (c"config", c"no"),
                (c"ytdl", c"no"),
                (c"load-scripts", c"no"),
                (c"osc", c"no"),
                (c"audio-display", c"no"),
                (c"access-references", c"no"),
            ];
            for (k, v) in cfg {
                (a.set_opt)(h, k.as_ptr(), v.as_ptr());
            }
            if (a.init)(h) < 0 {
                return None;
            }
            let mut p = [Param { kind: 1, data: c"sw".as_ptr() as _ }, Param { kind: 0, data: std::ptr::null_mut() }];
            if (a.rc_create)(&mut m.rc, h, p.as_mut_ptr()) < 0 {
                return None;
            }
            (a.rc_callback)(m.rc, Some(on_wake), std::ptr::null_mut());
            (a.wakeup)(h, Some(on_wake), std::ptr::null_mut());
            let f = CString::new(path.to_string_lossy().as_bytes()).ok()?;
            let cmd = [c"loadfile".as_ptr(), f.as_ptr(), std::ptr::null()];
            if (a.command)(h, cmd.as_ptr()) < 0 {
                return None;
            }
            Some(m)
        }
    }
    fn getd(&self, n: &CStr) -> f64 {
        let mut v = 0f64;
        unsafe { (self.a.get)(self.h, n.as_ptr(), DOUBLE, &mut v as *mut _ as _) };
        v
    }
    fn getf(&self, n: &CStr) -> bool {
        let mut v: c_int = 0;
        unsafe { (self.a.get)(self.h, n.as_ptr(), FLAG, &mut v as *mut _ as _) };
        v != 0
    }
    fn geti(&self, n: &CStr) -> i64 {
        let mut v = 0i64;
        unsafe { (self.a.get)(self.h, n.as_ptr(), INT, &mut v as *mut _ as _) };
        v
    }
    fn setd(&self, n: &CStr, mut v: f64) {
        unsafe { (self.a.set)(self.h, n.as_ptr(), DOUBLE, &mut v as *mut _ as _) };
    }
    fn setf(&self, n: &CStr, v: bool) {
        let mut v = v as c_int;
        unsafe { (self.a.set)(self.h, n.as_ptr(), FLAG, &mut v as *mut _ as _) };
    }
    fn size(&self) -> Option<(u32, u32)> {
        let (w, h) = (self.geti(c"dwidth"), self.geti(c"dheight"));
        (w > 0 && h > 0).then_some((w as u32, h as u32))
    }
}

impl Player for Mpv {
    fn status(&mut self) -> Status {
        unsafe {
            loop {
                let e = &*(self.a.wait)(self.h, 0.0);
                match e.id {
                    0 => break,
                    7 if !e.data.is_null() && (*e.data).reason == 4 => self.st = Status::Failed,
                    // FILE_LOADED: per i video si attende di conoscere le dimensioni.
                    8 if !self.video => self.st = Status::Ready(None),
                    21 => self.st = Status::Ready(None),
                    _ => {}
                }
            }
        }
        if self.video && self.st != Status::Failed {
            if let Some((w, h)) = self.size() {
                self.st = Status::Ready(Some(if self.turn() % 2 == 1 { (h, w) } else { (w, h) }));
            }
        }
        self.st
    }
    fn play(&mut self) {
        if self.ended() {
            self.seek(0.0);
        }
        self.setf(c"pause", false);
    }
    fn pause(&mut self) {
        self.setf(c"pause", true);
    }
    fn paused(&self) -> bool {
        self.getf(c"pause")
    }
    fn ended(&self) -> bool {
        self.getf(c"eof-reached")
    }
    fn seek(&mut self, t: f64) {
        self.setd(c"time-pos", t.max(0.0));
    }
    fn pos(&self) -> f64 {
        self.getd(c"time-pos")
    }
    fn dur(&self) -> f64 {
        self.getd(c"duration")
    }
    fn volume(&mut self, v: f32, muted: bool) {
        // mpv applica una curva cubica: la compensiamo per avere la stessa resa di Windows.
        self.setd(c"volume", (v as f64).cbrt() * 100.0);
        self.setf(c"mute", muted);
    }
    fn rate(&mut self, r: f64) {
        self.setd(c"speed", r);
    }
    fn looping(&mut self, on: bool) {
        unsafe { (self.a.set_opt)(self.h, c"loop-file".as_ptr(), if on { c"inf" } else { c"no" }.as_ptr()) };
    }
    fn frame(&mut self, g: &Gfx, size: (u32, u32), full: bool) -> Option<ID2D1Bitmap1> {
        if !self.video {
            return None;
        }
        let new = unsafe { (self.a.rc_update)(self.rc) } & 1 != 0;
        if let Some(n) = self.size() {
            let size = if self.turn() % 2 == 1 { (size.1, size.0) } else { size };
            let (w, h) = if full { n } else { crate::image_data::fit(n.0, n.1, (size.0.max(64), size.1.max(64))) };
            if new || self.last.as_ref().map(|l| l.1) != Some((w, h)) {
                let mut px = vec![0u8; (w * h * 4) as usize];
                let mut sz = [w as c_int, h as c_int];
                let mut stride = w as usize * 4;
                let mut block: c_int = 0;
                let mut p = [
                    Param { kind: 17, data: sz.as_mut_ptr() as _ },
                    Param { kind: 18, data: c"bgr0".as_ptr() as _ },
                    Param { kind: 19, data: &mut stride as *mut _ as _ },
                    Param { kind: 20, data: px.as_mut_ptr() as _ },
                    Param { kind: 12, data: &mut block as *mut _ as _ },
                    Param { kind: 0, data: std::ptr::null_mut() },
                ];
                if unsafe { (self.a.rc_render)(self.rc, p.as_mut_ptr()) } >= 0 {
                    px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
                    if let Ok(b) = g.upload(&ImageData { w, h, fw: w, fh: h, px, pages: 1 }) {
                        self.last = Some((b, (w, h)));
                    }
                }
            }
        }
        self.last.as_ref().map(|l| l.0.clone())
    }
    fn turn(&self) -> u8 {
        (self.geti(c"video-dec-params/rotate").rem_euclid(360) / 90) as u8
    }
    fn name(&self) -> &'static str {
        "mpv"
    }
    #[cfg(feature = "testkit")]
    fn sound(&self) -> bool {
        self.geti(c"aid") > 0
    }
    #[cfg(feature = "testkit")]
    fn dropped(&self) -> i64 {
        self.geti(c"frame-drop-count") + self.geti(c"decoder-frame-drop-count")
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        let (a, h, rc) = (self.a, self.h as usize, self.rc as usize);
        std::thread::spawn(move || unsafe {
            if rc != 0 {
                (a.rc_callback)(rc as H, None, std::ptr::null_mut());
                (a.rc_free)(rc as H);
            }
            (a.destroy)(h as H);
        });
    }
}

pub fn mpv_available() -> bool {
    api().is_some()
}

