//! Hand-drawn pieces used in several windows.

use crate::ui::{photos, theme};
use fltk::draw;
use fltk::enums::{Align, Color, Event, Font};
use fltk::{button::Button, image::SvgImage, input::Input, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Plus,
    Smile,
    Send,
    More,
    Close,
    Minimize,
    Maximize,
    Settings,
    /// Sun in the dark theme, moon in the light one.
    Theme,
    Channel,
    News,
    Collapsed,
    Expanded,
    /// The application icon, with its own colors (see assets/gen_icon.py).
    Logo,
    Play,
    Pause,
    Sound,
    Mute,
    Download,
    Reply,
    Edit,
    Pin,
    Copy,
    Link,
    Id,
    Unread,
    Trash,
    Message,
    Check,
    Users,
    UserPlus,
    Exit,
}

impl Icon {
    /// Drawing and side, in pixels, it was made for.
    fn source(self) -> (&'static str, i32) {
        macro_rules! svg {
            ($name:literal) => {
                include_str!(concat!("../../assets/ui/", $name, ".svg"))
            };
        }
        match self {
            Icon::Plus => (svg!("plus"), 20),
            Icon::Smile => (svg!("smile"), 20),
            Icon::Send => (svg!("send"), 20),
            Icon::More => (svg!("more"), 20),
            Icon::Settings => (svg!("settings"), 20),
            Icon::Theme if theme::is_dark() => (svg!("sun"), 20),
            Icon::Theme => (svg!("moon"), 20),
            Icon::Logo => (svg!("logo"), 18),
            Icon::Play => (svg!("play"), 20),
            Icon::Pause => (svg!("pause"), 20),
            Icon::Sound => (svg!("sound"), 20),
            Icon::Mute => (svg!("mute"), 20),
            Icon::Download => (svg!("download"), 20),
            Icon::Reply => (svg!("reply"), 16),
            Icon::Edit => (svg!("edit"), 16),
            Icon::Pin => (svg!("pin"), 16),
            Icon::Copy => (svg!("copy"), 16),
            Icon::Link => (svg!("link"), 16),
            Icon::Id => (svg!("id"), 16),
            Icon::Unread => (svg!("unread"), 16),
            Icon::Trash => (svg!("trash"), 16),
            Icon::Message => (svg!("message"), 16),
            Icon::Check => (svg!("check"), 16),
            Icon::Users => (svg!("users"), 16),
            Icon::UserPlus => (svg!("user-plus"), 16),
            Icon::Exit => (svg!("exit"), 16),
            Icon::Close => (svg!("close"), 16),
            Icon::Minimize => (svg!("minimize"), 16),
            Icon::Maximize => (svg!("maximize"), 16),
            Icon::Channel => (svg!("channel"), 16),
            Icon::News => (svg!("news"), 16),
            Icon::Collapsed => (svg!("collapsed"), 12),
            Icon::Expanded => (svg!("expanded"), 12),
        }
    }

    /// Draws the icon centered on a point.
    pub fn draw(self, cx: i32, cy: i32, ink: Color) {
        self.draw_sized(cx, cy, self.source().1, ink);
    }

    /// The same, at another side.
    pub fn draw_sized(self, cx: i32, cy: i32, size: i32, ink: Color) {
        thread_local! {
            static READY: RefCell<HashMap<(&'static str, (u8, u8, u8)), Option<SvgImage>>> = RefCell::default();
        }
        let (source, _) = self.source();
        let rgb = ink.to_rgb();
        READY.with_borrow_mut(|ready| {
            let image = ready.entry((source, rgb)).or_insert_with(|| {
                let color = format!("#{:02x}{:02x}{:02x}", rgb.0, rgb.1, rgb.2);
                SvgImage::from_data(&source.replace("currentColor", &color)).ok()
            });
            if let Some(image) = image {
                image.scale(size, size, true, true);
                image.draw(cx - size / 2, cy - size / 2, size, size);
            }
        });
    }
}

pub fn icon_button(icon: Icon, tip: &str) -> Button {
    let mut b = Button::default();
    b.set_tooltip(tip);
    b.clear_visible_focus();
    let hover = Rc::new(Cell::new(false));
    let over = hover.clone();
    b.handle(move |b, ev| {
        if matches!(ev, Event::Enter | Event::Leave) {
            over.set(ev == Event::Enter);
            b.redraw();
        }
        false
    });
    b.draw(move |b| {
        let (x, y, w, h) = (b.x(), b.y(), b.w(), b.h());
        draw::draw_rect_fill(x, y, w, h, theme::BG);
        let back = if hover.get() { theme::HOVER } else { theme::BG };
        let size = w.min(h).min(34);
        let (cx, cy) = (x + w / 2, y + h / 2);
        theme::rounded(cx - size / 2, cy - size / 2, size, size, 6, back);
        let ink = match (icon, hover.get()) {
            (Icon::Send, _) => theme::ACCENT,
            (_, true) => theme::TEXT,
            _ => theme::MUTED,
        };
        icon.draw(cx, cy, ink);
    });
    b
}

/// Common appearance of text fields.
pub fn field<I: InputExt>(mut input: I) -> I {
    input.set_frame(theme::FIELD);
    input.set_color(theme::PANEL);
    input.set_text_color(theme::TEXT);
    input.set_cursor_color(theme::TEXT);
    input.set_text_size(13);
    input
}

/// Single-line field with placeholder text while empty.
pub fn search_field(hint: &'static str) -> Input {
    let mut i = field(Input::default());
    i.draw(move |i| {
        if i.value().is_empty() {
            draw::set_font(Font::Helvetica, 13);
            draw::set_draw_color(theme::MUTED);
            clipped_text(hint, i.x() + 13, i.y(), i.w() - 20, i.h());
        }
    });
    i
}

const AVATARS: [u32; 8] = [
    0x5b63d3, 0x2f7fb8, 0x2b8a78, 0x4f8a3c, 0xb0702a, 0xc2554d, 0xb34f86, 0x8557bd,
];

/// Profile picture or, lacking one, the name's initial.
pub fn avatar(x: i32, y: i32, size: i32, id: &str, name: &str) {
    if photos::draw(id, x, y, size) {
        return;
    }
    let hash = id
        .bytes()
        .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    draw::draw_circle_fill(x, y, size, Color::from_hex(AVATARS[hash as usize % AVATARS.len()]));
    let initial: String = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    draw::set_font(Font::HelveticaBold, (size * 2 / 5).max(10));
    draw::set_draw_color(Color::White);
    draw::draw_text2(&initial, x, y, size, size, Align::Center);
}

/// Presence dot on the corner of an avatar, set off from the `back` background.
pub fn presence(x: i32, y: i32, size: i32, status: &str, back: Color) {
    let color = match status {
        "online" => theme::ONLINE,
        "idle" => theme::IDLE,
        "dnd" => theme::DND,
        _ => theme::OFFLINE,
    };
    let dot = (size / 4).max(7);
    draw::draw_circle_fill(x + size - dot - 1, y + size - dot - 1, dot + 4, back);
    draw::draw_circle_fill(x + size - dot + 1, y + size - dot + 1, dot, color);
}

/// Message counter for the user, right aligned, or a dot if there is only
/// something new (`fresh`). Returns the width taken.
pub fn badge(right: i32, cy: i32, count: u32, fresh: bool) -> i32 {
    if count == 0 {
        if !fresh {
            return 0;
        }
        draw::draw_circle_fill(right - 13, cy - 4, 8, theme::ACCENT);
        return 18;
    }
    let text = if count > 99 { "99+".into() } else { count.to_string() };
    draw::set_font(Font::HelveticaBold, 11);
    let w = (draw::width(&text) as i32 + 10).max(18);
    theme::rounded(right - w, cy - 9, w, 18, 9, theme::DND);
    draw::set_draw_color(Color::White);
    draw::draw_text2(&text, right - w, cy - 9, w, 18, Align::Center);
    w
}

/// Single-line text, shortened with an ellipsis if it does not fit.
pub fn clipped_text(text: &str, x: i32, y: i32, w: i32, h: i32) {
    let mut shown = text.replace(['\n', '\t'], " ");
    if draw::width(&shown) > w as f64 {
        while !shown.is_empty() && draw::width(&shown) + draw::width("…") > w as f64 {
            shown.pop();
        }
        shown.push('…');
    }
    let baseline = y + (h + draw::height()) / 2 - draw::descent();
    draw::draw_text(&shown, x, baseline);
}

/// Thin scrollbar drawn over the content.
#[derive(Clone, Copy)]
pub struct Scroll {
    pub view: i32,
    pub content: i32,
}

impl Scroll {
    /// Width of the mouse-sensitive band.
    pub const WIDTH: i32 = 12;

    pub fn max(self) -> i32 {
        (self.content - self.view).max(0)
    }

    fn size(self) -> i32 {
        let part = self.view as i64 * self.view as i64 / self.content.max(1) as i64;
        (part as i32).clamp(28, self.view.max(28))
    }

    /// Vertical position of the thumb for a content offset.
    fn thumb(self, offset: i32) -> i32 {
        let track = (self.view - self.size()).max(0) as i64;
        (offset as i64 * track / self.max().max(1) as i64) as i32
    }

    /// Content offset when the thumb is at `thumb`.
    pub fn offset(self, thumb: i32) -> i32 {
        let track = (self.view - self.size()).max(1) as i64;
        ((thumb as i64 * self.max() as i64 / track) as i32).clamp(0, self.max())
    }

    /// Point of the thumb where the mouse grabbed it; outside it, the center.
    pub fn grab(self, offset: i32, y: i32) -> i32 {
        let inside = y - self.thumb(offset);
        if (0..self.size()).contains(&inside) {
            inside
        } else {
            self.size() / 2
        }
    }

    pub fn paint(self, right: i32, top: i32, offset: i32) {
        if self.max() > 0 {
            let y = top + self.thumb(offset);
            theme::rounded(right - 8, y + 2, 5, self.size() - 4, 2, theme::THUMB);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Scroll;

    #[test]
    fn scroll_thumb_reaches_both_ends() {
        let s = Scroll { view: 400, content: 2000 };
        assert_eq!(s.offset(s.thumb(0)), 0);
        assert_eq!(s.offset(s.thumb(s.max())), s.max());
        assert_eq!(Scroll { view: 400, content: 100 }.max(), 0);
    }
}
