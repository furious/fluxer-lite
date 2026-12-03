//! Light and dark themes. The colors take free slots of the FLTK palette:
//! switching themes changes the palette and redraws, without recreating windows.

use fltk::enums::{Color, FrameType};
use fltk::prelude::*;
use fltk::window::DoubleWindow;
use fltk::{app, draw};
use std::sync::atomic::{AtomicBool, Ordering};

const fn slot(n: u32) -> Color {
    Color::from_rgbi(16 + n)
}

pub const BG: Color = slot(0);
pub const PANEL: Color = slot(1);
pub const HOVER: Color = slot(2);
pub const BORDER: Color = slot(3);
pub const TEXT: Color = slot(4);
pub const MUTED: Color = slot(5);
pub const ACCENT: Color = slot(6);
/// Subtle background in the accent color.
pub const SOFT: Color = slot(7);
pub const LINK: Color = slot(8);
pub const THUMB: Color = slot(9);
pub const ONLINE: Color = slot(10);
pub const IDLE: Color = slot(11);
pub const DND: Color = slot(12);
pub const OFFLINE: Color = slot(13);

/// (slot, light, dark)
const PALETTE: [(Color, u32, u32); 14] = [
    (BG, 0xfefefe, 0x1c1d22),
    (PANEL, 0xf3f4f7, 0x26282e),
    (HOVER, 0xeceef3, 0x2b2d34),
    (BORDER, 0xe0e3e9, 0x34373f),
    (TEXT, 0x1d2027, 0xe7e9ed),
    (MUTED, 0x666c79, 0x9a9fab),
    (ACCENT, 0x4f55d6, 0x5f67e3),
    (SOFT, 0xe6e8fd, 0x33376a),
    (LINK, 0x3d46c9, 0x9ba4ff),
    (THUMB, 0xc6cad3, 0x4a4e58),
    (ONLINE, 0x2fa65a, 0x3fb86b),
    (IDLE, 0xe0a01b, 0xeab03a),
    (DND, 0xd64545, 0xe25c5c),
    (OFFLINE, 0xa3a8b3, 0x6d727e),
];

static DARK: AtomicBool = AtomicBool::new(false);

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

/// Activates one of the themes and redraws the open windows.
pub fn apply(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
    for (color, light, night) in PALETTE {
        let hex = if dark { night } else { light };
        let (r, g, b) = ((hex >> 16) as u8, (hex >> 8) as u8, hex as u8);
        app::set_color(color, r, g, b);
        // Colors used by FLTK's own menus and dialogs.
        match color {
            BG => app::background(r, g, b),
            PANEL => app::background2(r, g, b),
            TEXT => app::foreground(r, g, b),
            ACCENT => app::set_selection_color(r, g, b),
            _ => {}
        }
    }
    app::redraw();
}

/// Frame of text fields.
pub const FIELD: FrameType = FrameType::RoundedBox;
/// Frame of accent buttons.
pub const SOLID: FrameType = FrameType::RFlatBox;

pub fn rounded(x: i32, y: i32, w: i32, h: i32, r: i32, c: Color) {
    draw::set_draw_color(c);
    draw::draw_rounded_rectf(x, y, w, h, r);
}

fn outlined(x: i32, y: i32, w: i32, h: i32, c: Color) {
    draw::draw_rect_fill(x, y, w, h, BG);
    rounded(x, y, w, h, 6, BORDER);
    rounded(x + 1, y + 1, w - 2, h - 2, 5, c);
}

fn solid(x: i32, y: i32, w: i32, h: i32, c: Color) {
    draw::draw_rect_fill(x, y, w, h, BG);
    rounded(x, y, w, h, 6, c);
}

fn square(x: i32, y: i32, w: i32, h: i32, c: Color) {
    draw::draw_rect_fill(x, y, w, h, BORDER);
    draw::draw_rect_fill(x + 1, y + 1, w - 2, h - 2, c);
}

/// Replaces FLTK's raised frames, including in dialogs.
pub fn install() {
    for frame in [
        FrameType::UpBox,
        FrameType::DownBox,
        FrameType::ThinUpBox,
        FrameType::ThinDownBox,
    ] {
        app::set_frame_type_cb(frame, outlined, 2, 2, 4, 4);
    }
    app::set_frame_type_cb(FrameType::BorderBox, square, 1, 1, 2, 2);
    app::set_frame_type_cb(FIELD, outlined, 8, 5, 16, 10);
    app::set_frame_type_cb(SOLID, solid, 2, 2, 4, 4);
}

/// Taskbar icon and window outline according to the theme.
pub fn title_bar(win: &DoubleWindow) {
    crate::tray::set_window_icon(win.raw_handle() as _);
    crate::win::dark_frame(win.raw_handle() as _, is_dark());
}
