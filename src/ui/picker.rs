//! Emojis, emotes and stickers, inside the conversation itself.

use crate::i18n as tr;
use crate::emoji;
use crate::model::Asset;
use crate::ui::chat::ChatCmd;
use crate::ui::widgets::{self, Scroll};
use crate::ui::{photos, theme, Msg};
use fltk::app::{self, MouseWheel, Sender};
use fltk::enums::{Align, Cursor, Event, Font};
use fltk::prelude::*;
use fltk::{draw, widget::Widget};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone)]
pub enum Pick {
    Emoji(&'static str),
    Emote(Asset),
    Sticker(Asset),
}

/// Name, tab width, side of each cell and side of the drawing in it.
const TABS: [(&str, i32, i32, i32); 3] =
    [("Emojis", 62, 34, 22), ("Emotes", 64, 42, 30), ("Stickers", 84, 88, 76)];
const HEAD: i32 = 34;
const PAD: i32 = 8;

#[derive(Default)]
struct Data {
    tab: usize,
    emotes: Vec<Asset>,
    stickers: Vec<Asset>,
    /// Picking a reaction, which does not accept stickers.
    reacting: bool,
    offset: i32,
    hot: Option<usize>,
    /// Point of the scroll thumb held by the mouse.
    grab: Option<i32>,
}

impl Data {
    fn tabs(&self) -> usize {
        if self.reacting { 2 } else { 3 }
    }

    fn count(&self) -> usize {
        match self.tab {
            0 => emoji::count(),
            1 => self.emotes.len(),
            _ => self.stickers.len(),
        }
    }

    /// Columns, width and height of each cell.
    fn grid(&self, w: i32) -> (i32, i32, i32) {
        let cell = TABS[self.tab].2;
        let room = (w - PAD - Scroll::WIDTH).max(cell);
        (room / cell, room / (room / cell), cell)
    }

    fn scroll(&self, w: &Widget) -> Scroll {
        let (columns, _, cell) = self.grid(w.w());
        let rows = (self.count() as i32 + columns - 1) / columns;
        Scroll { view: w.h() - HEAD, content: rows * cell + PAD }
    }

    fn tab_at(&self, x: i32) -> Option<usize> {
        let mut left = PAD;
        (0..self.tabs()).find(|&i| {
            left += TABS[i].1;
            x >= PAD && x < left
        })
    }

    fn item_at(&self, w: &Widget, x: i32, y: i32) -> Option<usize> {
        let (columns, width, cell) = self.grid(w.w());
        let (x, y) = (x - PAD, y - HEAD);
        if x < 0 || y < 0 || x >= columns * width {
            return None;
        }
        let i = (y + self.offset) / cell * columns + x / width;
        Some(i as usize).filter(|&i| i < self.count())
    }

    fn pick(&self, i: usize) -> Pick {
        match self.tab {
            0 => Pick::Emoji(emoji::text(i)),
            1 => Pick::Emote(self.emotes[i].clone()),
            _ => Pick::Sticker(self.stickers[i].clone()),
        }
    }

    fn paint(&self, w: &Widget) {
        let (x, y) = (w.x(), w.y());
        draw::push_clip(x, y, w.w(), w.h());
        draw::draw_rect_fill(x, y, w.w(), w.h(), theme::BG);
        draw::draw_rect_fill(x, y, w.w(), 1, theme::BORDER);
        let mut left = x + PAD;
        for (i, (label, width, ..)) in TABS.into_iter().enumerate().take(self.tabs()) {
            let active = i == self.tab;
            draw::set_font(Font::HelveticaBold, 12);
            draw::set_draw_color(if active { theme::TEXT } else { theme::MUTED });
            let label = if i == 2 { tr::stickers() } else { label };
            draw::draw_text2(label, left, y, width, HEAD - 2, Align::Center);
            if active {
                draw::draw_rect_fill(left + 6, y + HEAD - 5, width - 12, 2, theme::ACCENT);
            }
            left += width;
        }
        let list = if self.tab == 1 { &self.emotes } else { &self.stickers };
        if let Some(asset) = self.hot.filter(|_| self.tab > 0).and_then(|i| list.get(i)) {
            draw::set_font(Font::Helvetica, 11);
            draw::set_draw_color(theme::MUTED);
            widgets::clipped_text(&asset.name, left + 8, y, x + w.w() - left - 16, HEAD - 2);
        }

        draw::push_clip(x, y + HEAD, w.w(), w.h() - HEAD);
        if self.count() == 0 {
            draw::set_font(Font::Helvetica, 12);
            draw::set_draw_color(theme::MUTED);
            let text = if self.tab == 1 { tr::no_emotes() } else { tr::no_stickers() };
            draw::draw_text2(text, x, y + HEAD, w.w(), 60, Align::Center);
        }
        let (columns, width, cell) = self.grid(w.w());
        let size = TABS[self.tab].3;
        // Only what is in view is drawn, and therefore downloaded.
        let first = self.offset / cell * columns;
        let last = ((self.offset + w.h() - HEAD) / cell + 1) * columns;
        for i in first..last.min(self.count() as i32) {
            let (left, top) = (x + PAD + i % columns * width, y + HEAD + i / columns * cell - self.offset);
            if self.hot == Some(i as usize) {
                theme::rounded(left + 1, top + 1, width - 2, cell - 2, 6, theme::HOVER);
            }
            let (ix, iy) = (left + (width - size) / 2, top + (cell - size) / 2);
            // Emotes and stickers stay still in the list, to spare old machines.
            let url = match self.pick(i as usize) {
                Pick::Emoji(_) => {
                    if let Some(mut image) = emoji::image(i as usize, size) {
                        image.draw(ix, iy, size, size);
                    }
                    continue;
                }
                Pick::Emote(a) => photos::emote_url(&a.id, false),
                Pick::Sticker(a) => photos::sticker_url(&a.id, false),
            };
            photos::draw_asset(&url, ix, iy, size);
        }
        draw::pop_clip();
        self.scroll(w).paint(x + w.w(), y + HEAD, self.offset);
        draw::pop_clip();
    }
}

pub struct Picker {
    pub widget: Widget,
    data: Rc<RefCell<Data>>,
}

impl Picker {
    pub fn new(channel: &str, tx: Sender<Msg>) -> Self {
        let data = Rc::new(RefCell::new(Data::default()));
        let mut widget = Widget::default();
        widget.hide();
        let d = data.clone();
        widget.draw(move |w| {
            let mut d = d.borrow_mut();
            // The window may have grown.
            d.offset = d.offset.min(d.scroll(w).max());
            d.paint(w);
        });
        let (d, channel) = (data.clone(), channel.to_string());
        widget.handle(move |w, ev| {
            let mut d = d.borrow_mut();
            let (x, y) = (app::event_x() - w.x(), app::event_y() - w.y());
            let scroll = d.scroll(w);
            match ev {
                Event::Enter | Event::Move | Event::Leave => {
                    let inside = ev != Event::Leave;
                    d.hot = d.item_at(w, x, y).filter(|_| inside);
                    let hand = d.hot.is_some() || (inside && y < HEAD && d.tab_at(x).is_some());
                    if let Some(mut win) = w.window() {
                        win.set_cursor(if hand { Cursor::Hand } else { Cursor::Default });
                    }
                }
                Event::MouseWheel => {
                    let step = match app::event_dy() {
                        MouseWheel::Up => -66,
                        MouseWheel::Down => 66,
                        _ => 0,
                    };
                    d.offset = (d.offset + step).clamp(0, scroll.max());
                    d.hot = d.item_at(w, x, y);
                }
                Event::Push => {
                    if y < HEAD {
                        if let Some(tab) = d.tab_at(x) {
                            (d.tab, d.offset, d.hot) = (tab, 0, None);
                        }
                    } else if x >= w.w() - Scroll::WIDTH && scroll.max() > 0 {
                        d.grab = Some(scroll.grab(d.offset, y - HEAD));
                    } else if let Some(i) = d.item_at(w, x, y) {
                        tx.send(Msg::Chat(channel.clone(), ChatCmd::Pick(d.pick(i))));
                    }
                }
                Event::Drag => {
                    if let Some(grab) = d.grab {
                        d.offset = scroll.offset(y - HEAD - grab);
                    }
                }
                Event::Released => d.grab = None,
                _ => return false,
            }
            w.redraw();
            true
        });
        Picker { widget, data }
    }

    /// Prepares the list to be shown, on the last used tab.
    pub fn fill(&mut self, emotes: Vec<Asset>, stickers: Vec<Asset>, reacting: bool) {
        let mut d = self.data.borrow_mut();
        let tab = if reacting { d.tab.min(1) } else { d.tab };
        *d = Data { tab, emotes, stickers, reacting, ..Data::default() };
    }
}
