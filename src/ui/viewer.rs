//! Image or video in its own window. The image is downloaded at screen size, so
//! it can be maximized.

use crate::i18n as tr;
use crate::model::Attachment;
use crate::ui::chat::ChatCmd;
use crate::ui::chatview::{self, Action};
use crate::ui::frame::{self, Show};
use crate::ui::picture::Picture;
use crate::ui::video::{self, Video};
use crate::ui::widgets::Icon;
use crate::ui::{theme, Msg};
use crate::{media, win};
use fltk::app::Sender;
use fltk::enums::{Align, Color, Font};
use fltk::prelude::*;
use fltk::{button::Button, draw, frame::Frame, group::Flex, widget::Widget, window::DoubleWindow};
use std::cell::RefCell;
use std::rc::Rc;

const BAR: i32 = 44;
const SAVE: i32 = 88;
const BACK: u32 = 0x111216;

pub struct Viewer {
    pub win: DoubleWindow,
    /// Address of the requested image or temporary video file.
    pub source: String,
    /// Image, or the notice shown in its place.
    image: Rc<RefCell<Result<Picture, &'static str>>>,
    pub video: Option<Video>,
}

impl Viewer {
    /// Opens at the image size, if it fits comfortably on the monitor of window `near`.
    pub fn new(channel: &str, a: &Attachment, near: &DoubleWindow, tx: Sender<Msg>) -> Self {
        let screen = win::monitor_size(near.raw_handle() as _);
        let unit = near.pixels_per_unit();
        let side = |pixels: u32, screen: i32, least: i32, extra: i32| {
            let most = (screen as f32 / unit * 0.8) as i32;
            ((pixels as f32 / unit) as i32 + extra).min(most).max(least)
        };
        let (w, h) = a.dimensions();
        let w = side(w, screen.0, 420, 2);
        let controls = if a.is_video() { video::CONTROLS } else { 0 };
        let h = side(h, screen.1, 300, BAR + controls + 2);
        let mut win = frame::window(w, h, &a.filename);
        let mut column = Flex::new(1, 1, w - 2, h - 2, None).column();
        column.set_pad(0);

        let mut bar = Flex::default().row();
        bar.set_margins(14, 7, 4, 7);
        bar.set_pad(0);
        let mut name = Frame::default().with_align(Align::Left | Align::Inside | Align::Clip);
        let label = match a.size {
            // Images from links do not report their size.
            0 => a.filename.clone(),
            size => format!("{} ({})", a.filename, chatview::human_size(size)),
        };
        name.set_label(&label.replace('@', "@@"));
        name.set_label_size(13);
        name.set_label_color(theme::TEXT);
        let mut save = Button::default().with_label(tr::save());
        save.set_frame(theme::SOLID);
        save.set_down_frame(theme::SOLID);
        save.set_color(theme::ACCENT);
        save.set_selection_color(theme::ACCENT);
        save.set_label_color(Color::White);
        save.set_label_font(Font::HelveticaBold);
        save.set_label_size(13);
        bar.fixed(&save, SAVE);
        let (id, file) = (channel.to_string(), a.clone());
        save.set_callback(move |_| {
            tx.send(Msg::Chat(id.clone(), ChatCmd::View(Action::Download(file.clone()))));
        });
        let space = Frame::default();
        bar.fixed(&space, 6);
        frame::add_buttons(&mut bar, &[Icon::Minimize, Icon::Maximize, Icon::Close]);
        bar.end();
        column.fixed(&bar, BAR);

        let image = Rc::new(RefCell::new(Err(tr::loading_image())));
        let video = a.is_video().then(|| Video::new(&mut column));
        if video.is_none() {
            let mut area = Widget::default();
            let (shown, host) = (image.clone(), win.clone());
            area.draw(move |w| paint(&mut shown.borrow_mut(), w, host.pixels_per_unit() as f64));
        }
        column.end();
        win.end();
        win.resizable(&column);
        win.size_range(320, 240, 0, 0);
        win.set_callback(move |_| tx.send(Msg::CloseViewer));

        frame::show(&mut win, BAR, 3 * frame::BUTTON + SAVE + 10, true, Show::Hidden);
        win::place(win.raw_handle() as _, None);
        win::restore(win.raw_handle() as _);
        let source = if video.is_some() {
            media::temp_file(&a.filename).to_string_lossy().into_owned()
        } else {
            chatview::preview_url(a, screen).unwrap_or_default()
        };
        Viewer { win, source, image, video }
    }

    pub fn close(mut self) {
        // The player uses the window: it must finish before it.
        if let Some(v) = &mut self.video {
            v.say("");
        }
        DoubleWindow::delete(self.win);
    }

    pub fn animate(&mut self) {
        if self.image.borrow().as_ref().is_ok_and(Picture::moving) {
            self.win.redraw();
        }
    }

    pub fn set_image(&mut self, bytes: Option<&[u8]>) {
        *self.image.borrow_mut() = bytes
            .and_then(Picture::new)
            .ok_or(tr::image_failed());
        self.win.redraw();
    }
}

fn paint(image: &mut Result<Picture, &'static str>, w: &Widget, unit: f64) {
    match image {
        Ok(picture) => {
            let image = picture.frame();
            draw::draw_rect_fill(w.x(), w.y(), w.w(), w.h(), Color::from_hex(BACK));
            // The image comes in real pixels; the window uses screen-scale units.
            let (iw, ih) = (image.data_w() as f64 / unit, image.data_h() as f64 / unit);
            let fit = (w.w() as f64 / iw).min(w.h() as f64 / ih).min(1.0);
            let (iw, ih) = ((iw * fit) as i32, (ih * fit) as i32);
            image.scale(iw, ih, true, true);
            image.draw(w.x() + (w.w() - iw) / 2, w.y() + (w.h() - ih) / 2, iw, ih);
        }
        Err(text) => note(text, w.x(), w.y(), w.w(), w.h()),
    }
}

/// Notice in place of the image or video.
pub fn note(text: &str, x: i32, y: i32, w: i32, h: i32) {
    draw::draw_rect_fill(x, y, w, h, Color::from_hex(BACK));
    draw::set_font(Font::Helvetica, 13);
    draw::set_draw_color(Color::from_hex(0x9a9fab));
    draw::draw_text2(text, x + 16, y, w - 32, h, Align::Center | Align::Wrap);
}
