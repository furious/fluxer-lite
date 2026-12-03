//! Context menus, hand drawn: icons, groups and a highlight that follows the
//! mouse or the arrow keys.

use crate::ui::theme;
use crate::ui::widgets::Icon;
use crate::win;
use fltk::app;
use fltk::draw;
use fltk::enums::{Color, Event, Font, Key};
use fltk::prelude::*;
use fltk::{group::Group, window::MenuWindow};
use std::cell::Cell;
use std::rc::Rc;

const PAD: i32 = 6;
const ROW: i32 = 30;
/// Height of the line between two groups of items.
const GAP: i32 = 9;
/// Where the label starts, after the icon.
const TEXT: i32 = 38;
const MIN_W: i32 = 190;
const SIZE: i32 = 13;

#[derive(Clone, Copy)]
pub enum Mark {
    Icon(Icon),
    /// Colored dot, for presence states.
    Dot(Color),
}

pub struct Item<'a> {
    label: &'a str,
    mark: Mark,
    /// Destructive action, in red.
    danger: bool,
    /// Only information: cannot be chosen.
    inert: bool,
    /// Starts a new group.
    separated: bool,
    /// Current choice, with a check on the right.
    checked: bool,
}

impl<'a> Item<'a> {
    pub fn new(label: &'a str, icon: Icon) -> Self {
        Self::marked(label, Mark::Icon(icon))
    }

    pub fn marked(label: &'a str, mark: Mark) -> Self {
        Item { label, mark, danger: false, inert: false, separated: false, checked: false }
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn inert(mut self, inert: bool) -> Self {
        self.inert = inert;
        self
    }

    pub fn separated(mut self) -> Self {
        self.separated = true;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
}

/// What the drawing and the events need to know about an item.
struct Row {
    label: String,
    mark: Mark,
    danger: bool,
    inert: bool,
    separated: bool,
    checked: bool,
    y: i32,
}

fn row_at(rows: &[Row], width: i32, x: i32, y: i32) -> Option<usize> {
    if x < 0 || x >= width {
        return None;
    }
    rows.iter().position(|r| !r.inert && y >= r.y && y < r.y + ROW)
}

/// Next item that can be chosen, going around the ends.
fn step(rows: &[Row], from: Option<usize>, down: bool) -> Option<usize> {
    let n = rows.len();
    let start = from.unwrap_or(if down { n - 1 } else { 0 });
    (1..=n)
        .map(|k| (start + if down { k } else { n - k }) % n)
        .find(|&i| !rows[i].inert)
}

fn paint(rows: &[Row], w: i32, h: i32, hot: Option<usize>) {
    draw::draw_rect_fill(0, 0, w, h, theme::BORDER);
    draw::draw_rect_fill(1, 1, w - 2, h - 2, theme::BG);
    for (i, r) in rows.iter().enumerate() {
        if r.separated {
            draw::draw_rect_fill(PAD + 6, r.y - GAP / 2 - 1, w - 2 * PAD - 12, 1, theme::BORDER);
        }
        let lit = hot == Some(i);
        if lit {
            theme::rounded(PAD, r.y, w - 2 * PAD, ROW, 6, if r.danger { theme::DND } else { theme::ACCENT });
        }
        let (ink, icon_ink) = match (lit, r.danger, r.inert) {
            (true, ..) => (Color::White, Color::White),
            (_, true, _) => (theme::DND, theme::DND),
            (_, _, true) => (theme::MUTED, theme::MUTED),
            _ => (theme::TEXT, theme::MUTED),
        };
        let cy = r.y + ROW / 2;
        match r.mark {
            Mark::Icon(icon) => icon.draw_sized(PAD + 18, cy, 16, icon_ink),
            Mark::Dot(color) => draw::draw_circle_fill(PAD + 13, cy - 5, 10, color),
        }
        draw::set_font(Font::Helvetica, SIZE);
        draw::set_draw_color(ink);
        draw::draw_text(&r.label, TEXT, cy + (draw::height()) / 2 - draw::descent());
        if r.checked {
            Icon::Check.draw(w - PAD - 16, cy, icon_ink);
        }
    }
}

/// Menu at the mouse position. Returns the chosen index, or `None` if dismissed.
pub fn popup(items: &[Item]) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    draw::set_font(Font::Helvetica, SIZE);
    let mut y = PAD;
    let mut width = MIN_W;
    let rows: Vec<Row> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let separated = item.separated && i > 0;
            if separated {
                y += GAP;
            }
            let check = if item.checked { 28 } else { 0 };
            width = width.max(TEXT + draw::width(item.label).ceil() as i32 + 24 + check);
            let row = Row {
                label: item.label.to_string(),
                mark: item.mark,
                danger: item.danger,
                inert: item.inert,
                separated,
                checked: item.checked,
                y,
            };
            y += ROW;
            row
        })
        .collect();
    let (w, h) = (width, y + PAD);
    let rows = Rc::new(rows);

    // Opens down and to the right of the mouse; near an edge, to the other side.
    let (mx, my) = (app::event_x_root(), app::event_y_root());
    let (left, top, sw, sh) = app::screen_work_area(app::screen_num(mx, my));
    let x = if mx + w > left + sw { mx - w } else { mx }.max(left);
    let y = if my + h > top + sh { my - h } else { my }.max(top);

    // With a group under construction, the window would be created inside it.
    let group = Group::try_current();
    Group::set_current(None::<&Group>);
    let mut menu = MenuWindow::new(x, y, w, h, None);
    menu.end();
    menu.set_border(false);
    Group::set_current(group.as_ref());

    let hot = Rc::new(Cell::new(None::<usize>));
    let chosen = Rc::new(Cell::new(None::<usize>));
    let (list, over) = (rows.clone(), hot.clone());
    menu.draw(move |m| paint(&list, m.w(), m.h(), over.get()));
    let (list, over, done) = (rows.clone(), hot.clone(), chosen.clone());
    // A release only chooses after a press inside: the click that opened the menu
    // may still be going on.
    let armed = Cell::new(false);
    menu.handle(move |m, ev| {
        let (x, y) = (app::event_x_root() - m.x(), app::event_y_root() - m.y());
        let under = row_at(&list, m.w(), x, y);
        let point = |to: Option<usize>, m: &mut MenuWindow| {
            if over.replace(to) != to {
                m.redraw();
            }
        };
        match ev {
            Event::Enter | Event::Move | Event::Drag | Event::Leave => point(under, m),
            Event::Push => {
                if x < 0 || y < 0 || x >= m.w() || y >= m.h() {
                    m.hide();
                } else {
                    armed.set(true);
                    point(under, m);
                }
            }
            Event::Released => {
                if let Some(i) = under.filter(|_| armed.get()) {
                    done.set(Some(i));
                    m.hide();
                }
            }
            Event::KeyDown | Event::Shortcut => match app::event_key() {
                Key::Escape => m.hide(),
                Key::Up => point(step(&list, over.get(), false), m),
                Key::Down => point(step(&list, over.get(), true), m),
                Key::Enter | Key::KPEnter => {
                    if let Some(i) = over.get() {
                        done.set(Some(i));
                        m.hide();
                    }
                }
                _ => {}
            },
            _ => return false,
        }
        true
    });

    let owner = win::foreground();
    menu.show();
    win::round_corners(menu.raw_handle() as _);
    app::set_grab(Some(menu.clone()));
    while menu.shown() {
        let _ = app::wait_for(0.1);
        // Switching to another program dismisses the menu.
        let now = win::foreground();
        if now != owner && now != menu.raw_handle() as _ {
            break;
        }
    }
    app::set_grab(None::<MenuWindow>);
    menu.hide();
    MenuWindow::delete(menu);
    app::redraw();
    chosen.get()
}
