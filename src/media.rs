//! Video playback through Windows (MFPlay, available from Windows 7 on).

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use windows_sys::core::{s, w, GUID, HRESULT};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

// Positions in the IMFPMediaPlayer method table.
const RELEASE: usize = 2;
const PLAY: usize = 3;
const PAUSE: usize = 4;
const SET_POSITION: usize = 7;
const GET_POSITION: usize = 8;
const GET_DURATION: usize = 9;
const GET_STATE: usize = 13;
const GET_MUTE: usize = 23;
const SET_MUTE: usize = 24;
const UPDATE_VIDEO: usize = 32;
const SHUTDOWN: usize = 38;

const STATE_PLAYING: i32 = 2;
const STATE_PAUSED: i32 = 3;
/// VT_I8: time comes in units of 100 nanoseconds.
const INT64: u16 = 20;
const SECOND: f64 = 10_000_000.0;
const TIME: GUID = GUID::from_u128(0);

#[repr(C)]
struct Variant {
    kind: u16,
    reserved: [u16; 3],
    value: i64,
    rest: i64,
}

type Create =
    unsafe extern "system" fn(*const u16, i32, i32, *const c_void, *mut c_void, *mut *mut c_void) -> HRESULT;
type Plain = unsafe extern "system" fn(*mut c_void) -> HRESULT;
type GetInt = unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT;
type SetInt = unsafe extern "system" fn(*mut c_void, i32) -> HRESULT;
type Time = unsafe extern "system" fn(*mut c_void, *const GUID, *mut Variant) -> HRESULT;

/// Start of MFP_EVENT_HEADER.
#[repr(C)]
struct EventHeader {
    kind: i32,
    result: HRESULT,
}

/// Static COM object that receives the player events.
#[repr(C)]
struct Callback {
    table: &'static CallbackTable,
}

#[repr(C)]
struct CallbackTable {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    event: unsafe extern "system" fn(*mut c_void, *const EventHeader),
}

static CALLBACK: Callback = Callback {
    table: &CallbackTable { query, add_ref: count, release: count, event },
};

thread_local! {
    static FAILED: Cell<bool> = const { Cell::new(false) };
    static ON_EVENT: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

unsafe extern "system" fn query(this: *mut c_void, _: *const GUID, out: *mut *mut c_void) -> HRESULT {
    // The player only asks for IUnknown and the event interface itself.
    *out = this;
    0
}

unsafe extern "system" fn count(_: *mut c_void) -> u32 {
    1
}

/// Called on the UI thread, along with the window messages.
unsafe extern "system" fn event(_: *mut c_void, header: *const EventHeader) {
    if (*header).result < 0 {
        FAILED.set(true);
    }
    ON_EVENT.with_borrow(|f| {
        if let Some(f) = f {
            f();
        }
    });
}

/// Temporary file for a video. Also takes the chance to delete leftovers.
pub fn temp_file(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("FluxerLite");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let ext = name.rsplit('.').next().unwrap_or("");
    let known = (1..=4).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric());
    dir.join(format!("{stamp}.{}", if known { ext } else { "mp4" }))
}

/// Player method at position `index`.
///
/// # Safety
/// `T` must be the signature of that method in mfplay.h.
unsafe fn method<T: Copy>(player: *mut c_void, index: usize) -> T {
    let table = *(player as *const *const *const c_void);
    std::mem::transmute_copy(&*table.add(index))
}

/// A video being played. The file is deleted at the end.
pub struct Player {
    raw: *mut c_void,
    file: PathBuf,
}

impl Player {
    /// Starts playing `file` inside the `hwnd` window. `on_event` reports
    /// state changes.
    pub fn new(file: &Path, hwnd: *mut c_void, on_event: impl Fn() + 'static) -> Option<Self> {
        FAILED.set(false);
        ON_EVENT.set(Some(Box::new(on_event)));
        let url: Vec<u16> = file.to_string_lossy().encode_utf16().chain(Some(0)).collect();
        let mut raw = null_mut();
        // SAFETY: the signature is the one published in mfplay.h. The library is loaded
        // here because not every Windows edition has it.
        unsafe {
            let library = LoadLibraryW(w!("mfplay.dll"));
            if !library.is_null() {
                if let Some(create) = GetProcAddress(library, s!("MFPCreateMediaPlayer")) {
                    let create = std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(create);
                    let callback = &CALLBACK as *const Callback as *const c_void;
                    if create(url.as_ptr(), 1, 0, callback, hwnd, &mut raw) < 0 {
                        raw = null_mut();
                    }
                }
            }
        }
        (!raw.is_null()).then(|| Player { raw, file: file.into() })
    }

    fn call(&self, index: usize) {
        // SAFETY: used only with methods without arguments.
        unsafe { method::<Plain>(self.raw, index)(self.raw) };
    }

    fn get(&self, index: usize) -> i32 {
        let mut value = 0;
        // SAFETY: used only with methods that return a 32-bit integer.
        unsafe { method::<GetInt>(self.raw, index)(self.raw, &mut value) };
        value
    }

    fn time(&self, index: usize) -> f64 {
        let mut v = Variant { kind: 0, reserved: [0; 3], value: 0, rest: 0 };
        // SAFETY: `Variant` is at least as large as PROPVARIANT.
        let hr = unsafe { method::<Time>(self.raw, index)(self.raw, &TIME, &mut v) };
        if hr >= 0 && v.kind != 0 { v.value as f64 / SECOND } else { 0.0 }
    }

    /// Windows could not open or decode the video.
    pub fn failed(&self) -> bool {
        FAILED.get()
    }

    pub fn playing(&self) -> bool {
        self.get(GET_STATE) == STATE_PLAYING
    }

    pub fn toggle(&self) {
        self.call(if self.playing() { PAUSE } else { PLAY });
    }

    pub fn muted(&self) -> bool {
        self.get(GET_MUTE) != 0
    }

    pub fn toggle_mute(&self) {
        let mute = i32::from(!self.muted());
        // SAFETY: SetMute takes a BOOL.
        unsafe { method::<SetInt>(self.raw, SET_MUTE)(self.raw, mute) };
    }

    /// Position and duration, in seconds.
    pub fn times(&self) -> (f64, f64) {
        (self.time(GET_POSITION), self.time(GET_DURATION))
    }

    pub fn seek(&self, seconds: f64) {
        let mut v = Variant { kind: INT64, reserved: [0; 3], value: (seconds * SECOND) as i64, rest: 0 };
        // SAFETY: SetPosition only reads the value.
        unsafe { method::<Time>(self.raw, SET_POSITION)(self.raw, &TIME, &mut v) };
    }

    /// Adjusts a paused video to the new window size: Windows would only stretch the
    /// still frame. Seeking to the same position draws it again.
    pub fn refit(&self) {
        if self.get(GET_STATE) == STATE_PAUSED {
            self.seek(self.times().0);
        }
    }

    /// Redraws the current frame after the window was covered or resized.
    pub fn repaint(&self) {
        self.call(UPDATE_VIDEO);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.call(SHUTDOWN);
        self.call(RELEASE);
        ON_EVENT.set(None);
        let _ = std::fs::remove_file(&self.file);
    }
}
