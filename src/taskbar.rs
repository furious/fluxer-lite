//! Counter over the window's taskbar button (Windows 7 on).

use crate::tray;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

const CLSID_TASKBAR_LIST: GUID = GUID::from_u128(0x56fdf344_fd6d_11d0_958a_006097c9a090);
const IID_TASKBAR_LIST3: GUID = GUID::from_u128(0xea1afb91_9e28_4b86_90e9_9e9f8a5eefaf);

// Positions in the ITaskbarList3 method table.
const RELEASE: usize = 2;
const HR_INIT: usize = 3;
const SET_OVERLAY_ICON: usize = 18;

type Method = unsafe extern "system" fn(*mut c_void) -> HRESULT;
type SetOverlay = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void, *const u16) -> HRESULT;

#[derive(Default)]
pub struct Badges {
    /// Counter of each window and how many more times to reapply it: Windows
    /// discards it if the window button has not been created yet.
    shown: HashMap<isize, (u32, u8)>,
}

impl Badges {
    /// The window button was recreated and lost the counter.
    pub fn forget(&mut self, hwnd: *mut c_void) {
        self.shown.remove(&(hwnd as isize));
    }

    /// Called every second with the open windows.
    pub fn update(&mut self, windows: &[(*mut c_void, u32)]) {
        self.shown
            .retain(|h, _| windows.iter().any(|(w, _)| *w as isize == *h));
        let mut pending = Vec::new();
        for &(hwnd, count) in windows {
            let entry = self.shown.entry(hwnd as isize).or_insert((0, 3));
            if entry.0 != count {
                *entry = (count, 3);
            }
            if entry.1 > 0 {
                entry.1 -= 1;
                pending.push((hwnd, count));
            }
        }
        if !pending.is_empty() {
            apply(&pending);
        }
    }
}

fn apply(windows: &[(*mut c_void, u32)]) {
    // SAFETY: the interface follows the published ITaskbarList3 layout, is used only
    // on this thread and is released at the end. FLTK already initialized COM.
    unsafe {
        let mut list: *mut c_void = null_mut();
        let hr = CoCreateInstance(
            &CLSID_TASKBAR_LIST,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_TASKBAR_LIST3,
            &mut list,
        );
        if hr < 0 || list.is_null() {
            return;
        }
        let table = *(list as *const *const *const c_void);
        let method = |i: usize| std::mem::transmute::<*const c_void, Method>(*table.add(i));
        if method(HR_INIT)(list) >= 0 {
            let set = std::mem::transmute::<*const c_void, SetOverlay>(*table.add(SET_OVERLAY_ICON));
            for &(hwnd, count) in windows {
                set(list, hwnd, tray::badge_icon(count), null());
            }
        }
        method(RELEASE)(list);
    }
}
