//! Screen and controls of a video, inside the viewer window.

use crate::i18n as tr;
use crate::media::Player;
use crate::ui::theme;
use crate::ui::viewer::note;
use crate::ui::widgets::Icon;
use fltk::app;
use fltk::enums::{Align, Event, Font, Key};
use fltk::prelude::*;
use fltk::{draw, group::Flex, widget::Widget, window::SingleWindow};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

pub const CONTROLS: i32 = 40;
/// Space to the right of the time bar, for the clock and the sound button.
const RIGHT: i32 = 134;
const LEFT: i32 = 48;

type Stage = Rc<RefCell<Result<Player, String>>>;

pub struct Video {
    stage: Stage,
    /// Windows draws the video directly on this inner window.
    screen: SingleWindow,
    controls: Widget,
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn paint_controls(w: &Widget, player: Option<&Player>, drag: Option<f64>) {
    let (x, y, width, cy) = (w.x(), w.y(), w.w(), w.y() + w.h() / 2);
    draw::draw_rect_fill(x, y, width, w.h(), theme::BG);
    let Some(p) = player else { return };
    let icon = if p.playing() { Icon::Pause } else { Icon::Play };
    icon.draw(x + 24, cy, theme::TEXT);
    let icon = if p.muted() { Icon::Mute } else { Icon::Sound };
    icon.draw(x + width - 24, cy, theme::MUTED);
    let (now, total) = p.times();
    let part = drag.unwrap_or(if total > 0.0 { now / total } else { 0.0 }).clamp(0.0, 1.0);
    let track = width - LEFT - RIGHT;
    let done = (track as f64 * part) as i32;
    theme::rounded(x + LEFT, cy - 2, track, 4, 2, theme::THUMB);
    theme::rounded(x + LEFT, cy - 2, done.max(4), 4, 2, theme::ACCENT);
    draw::draw_circle_fill(x + LEFT + done - 6, cy - 6, 12, theme::ACCENT);
    draw::set_font(Font::Helvetica, 11);
    draw::set_draw_color(theme::MUTED);
    let text = format!("{} / {}", clock(part * total), clock(total));
    draw::draw_text2(&text, x + width - RIGHT + 8, y, RIGHT - 50, w.h(), Align::Center);
}

impl Video {
    /// Builds the screen and controls in the current column.
    pub fn new(column: &mut Flex) -> Self {
        let stage: Stage = Rc::new(RefCell::new(Err(tr::downloading_video().into())));
        let mut screen = SingleWindow::default();
        screen.end();
        let mut controls = Widget::default();
        column.fixed(&controls, CONTROLS);

        let s = stage.clone();
        screen.draw(move |w| match &*s.borrow() {
            Ok(player) => player.repaint(),
            Err(text) => note(text, 0, 0, w.w(), w.h()),
        });
        // Only once, after the size stops changing for a moment.
        let (s, resizes) = (stage.clone(), Rc::new(Cell::new(0u32)));
        screen.resize_callback(move |_, _, _, _, _| {
            let (s, resizes, turn) = (s.clone(), resizes.clone(), resizes.get().wrapping_add(1));
            resizes.set(turn);
            app::add_timeout3(0.15, move |_| {
                if let (true, Ok(p)) = (resizes.get() == turn, &*s.borrow()) {
                    p.refit();
                }
            });
        });
        let (s, mut c) = (stage.clone(), controls.clone());
        screen.handle(move |_, ev| {
            if ev == Event::Push {
                if let Ok(p) = &*s.borrow() {
                    p.toggle();
                }
                let _ = c.take_focus();
            }
            ev == Event::Push
        });

        let drag = Rc::new(Cell::new(None));
        let (s, d) = (stage.clone(), drag.clone());
        controls.draw(move |w| paint_controls(w, s.borrow().as_ref().ok(), d.get()));
        let s = stage.clone();
        controls.handle(move |w, ev| {
            let stage = s.borrow();
            let Ok(p) = &*stage else { return false };
            let x = app::event_x() - w.x();
            let track = w.w() - LEFT - RIGHT;
            let part = ((x - LEFT) as f64 / track.max(1) as f64).clamp(0.0, 1.0);
            match ev {
                Event::Focus | Event::Unfocus => return true,
                Event::KeyDown if app::event_key() == Key::from_char(' ') => p.toggle(),
                Event::Push if x < LEFT - 8 => p.toggle(),
                Event::Push if x > w.w() - 44 => p.toggle_mute(),
                Event::Push if x <= LEFT + track + 8 => drag.set(Some(part)),
                Event::Drag if drag.get().is_some() => drag.set(Some(part)),
                Event::Released => {
                    if let Some(part) = drag.take() {
                        p.seek(part * p.times().1);
                    }
                }
                Event::Push => {}
                _ => return false,
            }
            w.redraw();
            true
        });
        Video { stage, screen, controls }
    }

    /// Replaces the video with a notice.
    pub fn say(&mut self, text: &str) {
        let old = self.stage.replace(Err(text.into()));
        // Closing the player may redraw the window: only after the swap.
        drop(old);
        self.screen.redraw();
        self.controls.redraw();
    }

    pub fn play(&mut self, file: &Path) {
        let controls = self.controls.clone();
        let player = Player::new(file, self.screen.raw_handle() as _, move || controls.clone().redraw());
        match player {
            Some(p) => {
                let _ = self.stage.replace(Ok(p));
                let _ = self.controls.take_focus();
                self.screen.redraw();
                self.controls.redraw();
            }
            None => self.unsupported(),
        }
    }

    fn unsupported(&mut self) {
        self.say(tr::video_failed());
    }

    /// Called every second.
    pub fn tick(&mut self) {
        let failed = self.stage.borrow().as_ref().is_ok_and(Player::failed);
        if failed {
            self.unsupported();
        }
        self.controls.redraw();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn clock_shows_hours_only_when_needed() {
        assert_eq!(super::clock(65.9), "1:05");
        assert_eq!(super::clock(3725.0), "1:02:05");
    }
}
