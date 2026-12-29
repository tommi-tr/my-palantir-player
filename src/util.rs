use crate::lang as tx;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::SystemTime;
use windows::core::{Interface, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Converte e libera una stringa allocata da COM.
pub unsafe fn take_pwstr(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as _));
    s
}

/// Oggetto COM a thread libero (WIC, DirectWrite, PDF, Media Foundation) spostabile fra thread.
#[derive(Clone)]
pub struct Agile<T>(pub T);
unsafe impl<T> Send for Agile<T> {}
unsafe impl<T> Sync for Agile<T> {}

pub fn com_mta() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

pub fn com_sta() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    }
}

pub fn create<T: Interface>(clsid: &windows::core::GUID) -> windows::core::Result<T> {
    unsafe { CoCreateInstance(clsid, None, CLSCTX_INPROC_SERVER) }
}

pub const WM_WAKE: u32 = WM_APP + 1;
pub const WM_ACTION: u32 = WM_APP + 2;
static MAIN: AtomicIsize = AtomicIsize::new(0);

pub fn set_main(h: HWND) {
    MAIN.store(h.0 as isize, Ordering::SeqCst);
}

/// Sveglia la finestra: c'è posta da un altro thread.
pub fn wake() {
    let h = MAIN.load(Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as _)), WM_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn fmt_size(b: u64) -> String {
    let (v, u) = match b {
        0..=1023 => return format!("{b} {}", tx::bytes_unit(b)),
        1024..=1048575 => (b as f64 / 1024.0, "KB"),
        1048576..=1073741823 => (b as f64 / 1048576.0, "MB"),
        _ => (b as f64 / 1073741824.0, "GB"),
    };
    let s = if v >= 100.0 { format!("{v:.0}") } else if v >= 10.0 { format!("{v:.1}") } else { format!("{v:.2}") };
    format!("{} {u}", tx::decimal(&s))
}

pub fn fmt_int(n: u64) -> String {
    let s = n.to_string();
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push(tx::thousands());
        }
        o.push(c);
    }
    o
}

/// Secondi -> "3:07" oppure "1:02:09".
pub fn fmt_time(s: f64) -> String {
    let t = if s.is_finite() && s > 0.0 { s as u64 } else { 0 };
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
    } else {
        format!("{}:{:02}", t / 60, t % 60)
    }
}

pub fn fmt_date(t: SystemTime) -> String {
    use windows::Win32::System::SystemInformation::GetSystemTime;
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let Ok(d) = t.duration_since(SystemTime::UNIX_EPOCH) else { return String::new() };
    let ticks = d.as_nanos() as u64 / 100 + 116_444_736_000_000_000;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    unsafe {
        let (mut utc, mut loc) = (GetSystemTime(), SYSTEMTIME::default());
        if FileTimeToSystemTime(&ft, &mut utc).is_err() || SystemTimeToTzSpecificLocalTime(None, &utc, &mut loc).is_err() {
            return String::new();
        }
        format!("{}, {:02}:{:02}", tx::date(loc.wDay, loc.wMonth, loc.wYear), loc.wHour, loc.wMinute)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formatting() {
        let _g = tx::testing(tx::Lang::It);
        assert_eq!(fmt_size(500), "500 byte");
        assert_eq!(fmt_size(3_565_158), "3,40 MB");
        assert_eq!(fmt_int(1234567), "1.234.567");
        tx::set(tx::Lang::En);
        assert_eq!((fmt_size(500), fmt_size(3_565_158), fmt_int(1234567)), ("500 bytes".into(), "3.40 MB".into(), "1,234,567".into()));
        assert_eq!(fmt_time(187.9), "3:07");
        assert_eq!(fmt_time(3729.0), "1:02:09");
        assert_eq!(fmt_time(f64::NAN), "0:00");
    }
}
