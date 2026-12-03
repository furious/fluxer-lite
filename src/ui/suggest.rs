//! Emotes suggested while typing `:name`.

use crate::model::Asset;
use crate::ui::chat::ChatCmd;
use crate::ui::{photos, theme, widgets, Msg};
use fltk::app::{self, Sender};
use fltk::enums::{Event, Font, Key};
use fltk::prelude::*;
use fltk::{draw, widget::Widget};
use std::cell::RefCell;
use std::rc::Rc;

pub const LIMIT: usize = 5;
const ROW: i32 = 28;
const IMAGE: i32 = 20;

/// Start of the `:name` being typed before the cursor, and the name.
pub fn query(text: &str, cursor: usize) -> Option<(usize, &str)> {
    let before = text.get(..cursor)?;
    let start = before.rfind(':')?;
    let name = &before[start + 1..];
    // Times of day and the end of a complete `:name:` do not count.
    let loose = !before[..start].ends_with(|c: char| c.is_alphanumeric() || c == '_');
    let valid = name.starts_with(char::is_alphabetic) && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    (loose && valid).then_some((start, name))
}

#[derive(Default)]
struct Data {
    list: Vec<Asset>,
    chosen: usize,
}

#[derive(Clone)]
pub struct Suggest {
    pub widget: Widget,
    data: Rc<RefCell<Data>>,
    channel: String,
    tx: Sender<Msg>,
}

impl Suggest {
    pub fn new(channel: &str, tx: Sender<Msg>) -> Self {
        let mut widget = Widget::default();
        widget.hide();
        let mut this = Suggest { widget, data: Rc::default(), channel: channel.into(), tx };
        let data = this.data.clone();
        this.widget.draw(move |w| {
            let d = data.borrow();
            draw::draw_rect_fill(w.x(), w.y(), w.w(), w.h(), theme::BG);
            draw::draw_rect_fill(w.x(), w.y(), w.w(), 1, theme::BORDER);
            for (i, a) in d.list.iter().enumerate() {
                let y = w.y() + 4 + i as i32 * ROW;
                if i == d.chosen {
                    theme::rounded(w.x() + 8, y, w.w() - 16, ROW, 6, theme::HOVER);
                }
                photos::draw_asset(&photos::emote_url(&a.id, false), w.x() + 16, y + (ROW - IMAGE) / 2, IMAGE);
                draw::set_font(Font::Helvetica, 12);
                draw::set_draw_color(theme::TEXT);
                widgets::clipped_text(&format!(":{}:", a.name), w.x() + 44, y, w.w() - 60, ROW);
            }
        });
        let s = this.clone();
        this.widget.handle(move |w, ev| match ev {
            Event::Enter | Event::Move | Event::Push => {
                let row = ((app::event_y() - w.y() - 4).max(0) / ROW) as usize;
                {
                    let mut d = s.data.borrow_mut();
                    d.chosen = row.min(d.list.len().saturating_sub(1));
                }
                w.redraw();
                if ev == Event::Push {
                    s.accept();
                }
                true
            }
            _ => false,
        });
        this
    }

    fn accept(&self) {
        let d = self.data.borrow();
        if let Some(a) = d.list.get(d.chosen) {
            self.tx.send(Msg::Chat(self.channel.clone(), ChatCmd::Complete(a.name.clone())));
        }
    }

    /// Keys that pick from the list, received by the text box.
    pub fn key(&mut self, key: Key) -> bool {
        if !self.widget.visible() {
            return false;
        }
        match key {
            Key::Up | Key::Down => {
                let mut d = self.data.borrow_mut();
                let count = d.list.len().max(1);
                d.chosen = (d.chosen + if key == Key::Down { 1 } else { count - 1 }) % count;
            }
            Key::Enter | Key::KPEnter | Key::Tab => self.accept(),
            _ => return false,
        }
        self.widget.redraw();
        true
    }

    /// Replaces the suggestions. Returns the needed height, if it or the list changed.
    pub fn fill(&mut self, list: Vec<Asset>) -> Option<i32> {
        let mut d = self.data.borrow_mut();
        if d.list.iter().map(|a| &a.id).eq(list.iter().map(|a| &a.id)) {
            return None;
        }
        *d = Data { list, chosen: 0 };
        Some(d.list.len() as i32 * ROW + 8)
    }
}

#[cfg(test)]
mod tests {
    use super::query;

    #[test]
    fn finds_the_emote_being_typed() {
        let at_end = |s: &'static str| query(s, s.len());
        assert_eq!(at_end("olá :ga"), Some((5, "ga")));
        assert_eq!(query(":gato x", 3), Some((0, "ga")));
        for text in [":", ": a", ":3", "10:a", ":oi:", ":oi:a", "https://a"] {
            assert_eq!(at_end(text), None, "{text}");
        }
    }
}
