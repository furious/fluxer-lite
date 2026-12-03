//! Small direct calls to Windows, all available on Windows 7.

use crate::i18n as tr;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::ptr::{null, null_mut};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{LocalFree, FILETIME, RECT, SYSTEMTIME};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT, SND_SYSTEM};
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FlashWindowEx, GetForegroundWindow, GetWindowRect, IsIconic, IsWindowVisible, SetForegroundWindow,
    SetWindowPos, ShowWindow, SystemParametersInfoW, FLASHWINFO, FLASHW_ALL, FLASHW_TIMERNOFG,
    SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL,
};

fn dpapi(data: &[u8], protect: bool) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: `input` points to `data` during the call; `output` is allocated
    // by Windows and freed with LocalFree right after the copy.
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return None;
        }
        let copy = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData as _);
        Some(copy)
    }
}

/// Encrypts a secret for the current Windows user (DPAPI).
pub fn protect(secret: &str) -> Option<String> {
    dpapi(secret.as_bytes(), true).map(|b| STANDARD.encode(b))
}

pub fn unprotect(stored: &str) -> Option<String> {
    let bytes = STANDARD.decode(stored).ok()?;
    String::from_utf8(dpapi(&bytes, false)?).ok()
}

/// Converts an ISO 8601 UTC time to the local zone.
fn local(iso: &str) -> Option<SYSTEMTIME> {
    let num = |r: std::ops::Range<usize>| iso.get(r).and_then(|s| s.parse::<u16>().ok());
    let (Some(year), Some(month), Some(day), Some(hour), Some(minute)) =
        (num(0..4), num(5..7), num(8..10), num(11..13), num(14..16))
    else {
        return None;
    };
    let utc = SYSTEMTIME {
        wYear: year,
        wMonth: month,
        wDayOfWeek: 0,
        wDay: day,
        wHour: hour,
        wMinute: minute,
        wSecond: 0,
        wMilliseconds: 0,
    };
    // SAFETY: all pointers refer to valid local structures.
    unsafe {
        let mut local: SYSTEMTIME = std::mem::zeroed();
        Some(if SystemTimeToTzSpecificLocalTime(null(), &utc, &mut local) == 0 { utc } else { local })
    }
}

/// Local date written out, as in the separator between days of a conversation.
pub fn local_day(iso: &str) -> String {
    let Some(date) = local(iso) else { return String::new() };
    let month = tr::months().split(' ').nth(usize::from(date.wMonth).saturating_sub(1)).unwrap_or_default();
    tr::long_date(date.wDay, month, date.wYear)
}

/// Short local date and time. Today's messages show only the time.
pub fn local_time(iso: &str) -> String {
    let Some(local) = local(iso) else { return String::new() };
    let now = unsafe {
        let mut ft: FILETIME = std::mem::zeroed();
        let mut now: SYSTEMTIME = std::mem::zeroed();
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let ticks = (secs + 11_644_473_600) * 10_000_000;
        ft.dwLowDateTime = ticks as u32;
        ft.dwHighDateTime = (ticks >> 32) as u32;
        let mut sys: SYSTEMTIME = std::mem::zeroed();
        FileTimeToSystemTime(&ft, &mut sys);
        if SystemTimeToTzSpecificLocalTime(null(), &sys, &mut now) == 0 {
            now = sys;
        }
        now
    };
    if (local.wYear, local.wMonth, local.wDay) == (now.wYear, now.wMonth, now.wDay) {
        format!("{:02}:{:02}", local.wHour, local.wMinute)
    } else {
        let (first, second) = match tr::lang() {
            tr::Lang::En => (local.wMonth, local.wDay),
            tr::Lang::Pt => (local.wDay, local.wMonth),
        };
        format!("{first:02}/{second:02} {:02}:{:02}", local.wHour, local.wMinute)
    }
}

/// Argument used when starting with Windows: opens only the icon near the clock.
pub const HIDDEN_ARG: &str = "--oculto";
const RUN_KEY: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_NAME: *const u16 = w!("FluxerLite");

/// Whether the program starts with Windows for the current user.
pub fn autostart() -> bool {
    // SAFETY: only queries whether the value exists, without copying data.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_NAME,
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            null_mut(),
        ) == 0
    }
}

pub fn set_autostart(on: bool) {
    let Ok(exe) = std::env::current_exe() else { return };
    let command: Vec<u16> = format!("\"{}\" {HIDDEN_ARG}", exe.display())
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // SAFETY: the strings are zero-terminated and the size is given in bytes.
    unsafe {
        if on {
            let size = (command.len() * 2) as u32;
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME, REG_SZ, command.as_ptr() as _, size);
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME);
        }
    }
}

/// New message sound, generated by assets/gen_sound.py.
static MESSAGE_SOUND: &[u8] = include_bytes!("../assets/message.wav");

/// Flashes the window's taskbar button until it gets focus.
pub fn notify(hwnd: *mut std::ffi::c_void, sound: bool) {
    let info = FLASHWINFO {
        cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
        hwnd: hwnd as _,
        dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG,
        uCount: 0,
        dwTimeout: 0,
    };
    // SAFETY: `hwnd` is the handle of a shown FLTK window; the sound is static.
    unsafe {
        FlashWindowEx(&info);
        if sound {
            // Follows the volume of system sounds in the Windows mixer.
            let flags = SND_MEMORY | SND_ASYNC | SND_NODEFAULT | SND_SYSTEM;
            PlaySoundW(MESSAGE_SOUND.as_ptr() as _, null_mut(), flags);
        }
    }
}

/// Darkens the outline Windows draws on the window. Windows 7 does not know the attribute and ignores it.
pub fn dark_frame(hwnd: *mut std::ffi::c_void, dark: bool) {
    let value = i32::from(dark);
    // SAFETY: `value` lives during the call and has the given size.
    unsafe {
        DwmSetWindowAttribute(
            hwnd as _,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            &value as *const i32 as _,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

/// Rounds the corners of a window without a frame. Only Windows 11 does it.
pub fn round_corners(hwnd: *mut std::ffi::c_void) {
    // DWMWA_WINDOW_CORNER_PREFERENCE and DWMWCP_ROUND.
    let (attribute, value) = (33, 2i32);
    // SAFETY: `value` lives during the call and has the given size.
    unsafe {
        DwmSetWindowAttribute(hwnd as _, attribute, &value as *const i32 as _, std::mem::size_of::<i32>() as u32);
    }
}

/// Window the user is working in.
pub fn foreground() -> *mut std::ffi::c_void {
    // SAFETY: only reads a handle.
    unsafe { GetForegroundWindow() as _ }
}

pub fn is_foreground(hwnd: *mut std::ffi::c_void) -> bool {
    // SAFETY: only compares window handles.
    unsafe { GetForegroundWindow() == hwnd as _ }
}

/// Positions the window on the primary monitor: bottom right corner, `corner`
/// away from the edges, or centered. Shrinks one that does not fit the screen.
pub fn place(hwnd: *mut std::ffi::c_void, corner: Option<i32>) {
    let mut area = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let mut r = area;
    // SAFETY: both structures are local.
    unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut area as *mut RECT as _, 0);
        GetWindowRect(hwnd as _, &mut r);
        let fit = |from: i32, to: i32, size: i32| {
            let size = size.min(to - from - 2 * corner.unwrap_or(0));
            let room = to - from - size;
            (from + corner.map_or(room / 2, |margin| room - margin), size)
        };
        let (x, w) = fit(area.left, area.right, r.right - r.left);
        let (y, h) = fit(area.top, area.bottom, r.bottom - r.top);
        SetWindowPos(hwnd as _, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// Width and height, in pixels, of the monitor the window is on.
pub fn monitor_size(hwnd: *mut std::ffi::c_void) -> (i32, i32) {
    // SAFETY: the structure is local and `cbSize` gives the size.
    unsafe {
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(hwnd as _, MONITOR_DEFAULTTONEAREST), &mut info);
        let r = info.rcMonitor;
        (r.right - r.left, r.bottom - r.top)
    }
}

/// Changes the width keeping the right side in place, unless the screen runs out.
pub fn set_width(hwnd: *mut std::ffi::c_void, width: i32) {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: the structures are local and `cbSize` gives the size.
    unsafe {
        GetWindowRect(hwnd as _, &mut r);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(hwnd as _, MONITOR_DEFAULTTONEAREST), &mut info);
        let x = (r.right - width).max(info.rcWork.left);
        SetWindowPos(
            hwnd as _,
            null_mut(),
            x,
            r.top,
            width,
            r.bottom - r.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub fn is_hidden(hwnd: *mut std::ffi::c_void) -> bool {
    // SAFETY: only queries the window state.
    unsafe { IsWindowVisible(hwnd as _) == 0 }
}

pub fn hide(hwnd: *mut std::ffi::c_void) {
    // SAFETY: `hwnd` is the handle of a shown FLTK window.
    unsafe {
        ShowWindow(hwnd as _, SW_HIDE);
    }
}

/// Shows a hidden or minimized window and brings it to the front.
pub fn restore(hwnd: *mut std::ffi::c_void) {
    // SAFETY: `hwnd` is the handle of a shown FLTK window.
    unsafe {
        ShowWindow(hwnd as _, if IsIconic(hwnd as _) != 0 { SW_RESTORE } else { SW_SHOW });
        SetForegroundWindow(hwnd as _);
    }
}

/// Opens a link in the default browser. Only accepts http and https.
pub fn open_link(url: &str) {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return;
    }
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (verb, target) = (wide("open"), wide(url));
    // SAFETY: both strings are zero-terminated and live during the call.
    unsafe {
        ShellExecuteW(null_mut(), verb.as_ptr(), target.as_ptr(), null(), null(), SW_SHOWNORMAL);
    }
}
