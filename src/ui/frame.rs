//! Windows without the Windows frame. Moving, resizing and snapping to the sides
//! remain the system's job: only the area taken by the frame is removed.

use crate::i18n as tr;
use crate::ui::theme;
use crate::ui::widgets::{self, Icon};
use fltk::enums::{Align, Font, FrameType};
use fltk::prelude::*;
use fltk::{frame::Frame, group::{Flex, Group}, widget::Widget, window::DoubleWindow};
use std::cell::RefCell;
use std::collections::HashMap;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmIsCompositionEnabled};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
#[cfg(target_pointer_width = "32")]
use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowLongW as get_window_long, SetWindowLongW as set_window_long};
#[cfg(target_pointer_width = "64")]
use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW as get_window_long, SetWindowLongPtrW as set_window_long};

/// Height of the top bar of simple windows.
pub const BAR: i32 = 36;
/// Width of each bar button.
pub const BUTTON: i32 = 34;
/// Band at the edges that resizes the window.
const EDGE: i32 = 5;

#[derive(Clone)]
struct Shape {
    win: DoubleWindow,
    /// Original window procedure (FLTK).
    previous: WNDPROC,
    /// Height of the band that drags the window.
    drag: i32,
    /// Space for the buttons, to the right of that band.
    buttons: i32,
    /// Another stretch with buttons: distance from the right side and width.
    gap: (i32, i32),
    resizable: bool,
}

thread_local! {
    static SHAPES: RefCell<HashMap<isize, Shape>> = RefCell::new(HashMap::new());
}

/// Creates the window, centered. The content must leave a 1 pixel outline.
pub fn window(w: i32, h: i32, title: &str) -> DoubleWindow {
    // With a group under construction, the window would be created inside it.
    Group::set_current(None::<&Group>);
    let mut win = DoubleWindow::default().with_size(w, h).center_screen();
    win.set_label(title);
    win.set_border(false);
    win.set_frame(FrameType::BorderBox);
    win.set_color(theme::BG);
    win
}

/// Adds the window buttons to a row.
pub fn add_buttons(row: &mut Flex, icons: &[Icon]) {
    for &icon in icons {
        let tip = match icon {
            Icon::Minimize => tr::minimize(),
            Icon::Maximize => tr::maximize(),
            _ => tr::close(),
        };
        let mut b = widgets::icon_button(icon, tip);
        row.fixed(&b, BUTTON);
        b.set_callback(move |b| {
            let Some(win) = b.window() else { return };
            let hwnd = win.raw_handle() as HWND;
            // SAFETY: `hwnd` is the shown window that contains the button.
            unsafe {
                let (msg, command) = match icon {
                    Icon::Minimize => (WM_SYSCOMMAND, SC_MINIMIZE),
                    Icon::Maximize if IsZoomed(hwnd) != 0 => (WM_SYSCOMMAND, SC_RESTORE),
                    Icon::Maximize => (WM_SYSCOMMAND, SC_MAXIMIZE),
                    _ => (WM_CLOSE, 0),
                };
                PostMessageW(hwnd, msg, command as _, 0);
            }
        });
    }
}

/// Top bar with icon, title and buttons, as wide as the current window.
pub fn bar(width: i32, title: &str, icons: &[Icon]) -> Flex {
    let mut row = Flex::new(1, 1, width - 2, BAR, None).row();
    row.set_margins(14, 1, 4, 1);
    row.set_pad(0);
    let mut logo = Widget::default();
    logo.draw(|w| Icon::Logo.draw(w.x() + 9, w.y() + w.h() / 2, theme::ACCENT));
    row.fixed(&logo, 26);
    let mut name = Frame::default().with_align(Align::Left | Align::Inside | Align::Clip);
    name.set_label(&title.replace('@', "@@"));
    name.set_label_font(Font::HelveticaBold);
    name.set_label_size(12);
    name.set_label_color(theme::MUTED);
    add_buttons(&mut row, icons);
    row.end();
    row
}

#[derive(Clone, Copy, PartialEq)]
pub enum Show {
    /// In the foreground.
    Active,
    /// Only on the taskbar, without stealing anyone's focus.
    Minimized,
    /// Visible, but behind the window in use.
    Behind,
    Hidden,
}

/// Shows a window without the Windows frame. `drag` is the height of the band that
/// drags it and `buttons`, the space taken by buttons to its right.
pub fn show(win: &mut DoubleWindow, drag: i32, buttons: i32, resizable: bool, how: Show) {
    if how == Show::Minimized {
        win.iconize();
    } else {
        win.show();
    }
    let hwnd = win.raw_handle() as HWND;
    let mut style = WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS | WS_SYSMENU | WS_MINIMIZEBOX | WS_THICKFRAME;
    if resizable {
        style |= WS_MAXIMIZEBOX;
    }
    // SAFETY: `hwnd` belongs to this thread. The original procedure stays in
    // SHAPES until WM_NCDESTROY, the window's last message.
    unsafe {
        // The taskbar only honors the style change on a hidden window.
        ShowWindow(hwnd, SW_HIDE);
        let previous = get_window_long(hwnd, GWLP_WNDPROC) as isize;
        SHAPES.with_borrow_mut(|s| {
            s.insert(
                hwnd as isize,
                Shape {
                    win: win.clone(),
                    previous: std::mem::transmute::<isize, WNDPROC>(previous),
                    drag,
                    buttons,
                    gap: (0, 0),
                    resizable,
                },
            )
        });
        set_window_long(hwnd, GWLP_WNDPROC, procedure as *const () as isize as _);
        SetWindowLongW(hwnd, GWL_STYLE, style as i32);
        SetWindowLongW(hwnd, GWL_EXSTYLE, (WS_EX_APPWINDOW | WS_EX_CONTROLPARENT) as i32);
        // One pixel of frame is enough for Windows to draw the shadow.
        let margins = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 0,
            cyBottomHeight: 1,
        };
        DwmExtendFrameIntoClientArea(hwnd, &margins);
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        theme::title_bar(win);
        match how {
            Show::Active => {
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
            }
            Show::Minimized => {
                ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
            }
            Show::Behind => {
                let keep = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                SetWindowPos(hwnd, GetForegroundWindow(), 0, 0, 0, 0, keep | SWP_SHOWWINDOW);
            }
            Show::Hidden => {}
        }
    }
}

/// Reserves for buttons another stretch of the band that drags the window.
pub fn set_gap(win: &DoubleWindow, right: i32, width: i32) {
    SHAPES.with_borrow_mut(|s| {
        if let Some(shape) = s.get_mut(&(win.raw_handle() as isize)) {
            shape.gap = (right, width);
        }
    });
}

/// Prevents maximizing the window, including by double click or snapping to the top.
pub fn no_maximize(win: &DoubleWindow) {
    let hwnd = win.raw_handle() as HWND;
    // SAFETY: `hwnd` is an already created window of this thread.
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE);
        SetWindowLongW(hwnd, GWL_STYLE, style & !(WS_MAXIMIZEBOX as i32));
    }
}

fn hit_test(hwnd: HWND, shape: &Shape, lp: LPARAM) -> u32 {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: `r` is local; `hwnd` is the window that received the message.
    let zoomed = unsafe {
        GetWindowRect(hwnd, &mut r);
        IsZoomed(hwnd) != 0
    };
    let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
    let scaled = |n: i32| (n as f32 * shape.win.pixels_per_unit()) as i32;
    if shape.resizable && !zoomed {
        let edge = scaled(EDGE);
        let left = x < r.left + edge;
        let right = x >= r.right - edge;
        let top = y < r.top + edge;
        let bottom = y >= r.bottom - edge;
        let side = match (left, right, top, bottom) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (true, ..) => HTLEFT,
            (_, true, ..) => HTRIGHT,
            (_, _, true, _) => HTTOP,
            (.., true) => HTBOTTOM,
            _ => HTCLIENT,
        };
        if side != HTCLIENT {
            return side;
        }
    }
    let (right, width) = shape.gap;
    let in_gap = x < r.right - scaled(right) && x >= r.right - scaled(right + width);
    if y < r.top + scaled(shape.drag) && x < r.right - scaled(shape.buttons) && !in_gap {
        HTCAPTION
    } else {
        HTCLIENT
    }
}

fn composited() -> bool {
    let mut on = 0;
    // SAFETY: `on` is a local variable.
    unsafe { DwmIsCompositionEnabled(&mut on) == 0 && on != 0 }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Copied so as not to keep the borrow: the calls below may reenter here.
    let shape = SHAPES.with_borrow(|s| s.get(&(hwnd as isize)).cloned());
    let Some(shape) = shape else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    match msg {
        // Client area = whole window. Maximized, it would go past the screen limits.
        WM_NCCALCSIZE if wp != 0 => {
            if IsZoomed(hwnd) != 0 {
                let mut info: MONITORINFO = std::mem::zeroed();
                info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) != 0 {
                    (*(lp as *mut NCCALCSIZE_PARAMS)).rgrc[0] = info.rcWork;
                }
            }
            0
        }
        WM_NCHITTEST => hit_test(hwnd, &shape, lp) as LRESULT,
        // Without Aero, Windows would draw the classic frame over the content.
        WM_NCACTIVATE => DefWindowProcW(hwnd, msg, wp, -1),
        WM_NCPAINT if !composited() => 0,
        _ => {
            if msg == WM_NCDESTROY {
                SHAPES.with_borrow_mut(|s| s.remove(&(hwnd as isize)));
            }
            CallWindowProcW(shape.previous, hwnd, msg, wp, lp)
        }
    }
}
