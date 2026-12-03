//! Sign-in window.

use crate::i18n as tr;
use crate::config::Config;
use crate::ui::widgets::{field, Icon};
use crate::ui::frame::{self, Show};
use crate::ui::{theme, Msg};
use fltk::app::Sender;
use fltk::enums::{Align, Color, Event, Font, Key};
use crate::win;
use fltk::prelude::*;
use fltk::{app, button::Button, button::CheckButton, frame::Frame};
use fltk::{input::Input, input::InputType, input::SecretInput, window::DoubleWindow};

const X: i32 = 32;
const W: i32 = 256;

pub struct LoginWindow {
    pub win: DoubleWindow,
    server: Input,
    user: Input,
    password: SecretInput,
    remember: CheckButton,
    code_label: Frame,
    code: Input,
    button: Button,
    status: Frame,
}

pub struct Form {
    pub server: String,
    pub user: String,
    pub password: String,
    pub code: String,
    pub remember: bool,
}

fn label(y: i32, text: &'static str) -> Frame {
    let mut f = Frame::new(X, y, W, 18, text).with_align(Align::Left | Align::Inside);
    f.set_label_size(12);
    f.set_label_color(theme::MUTED);
    f
}

impl LoginWindow {
    pub fn new(cfg: &Config, how: Show, tx: Sender<Msg>) -> Self {
        let mut win = frame::window(320, 500, tr::login_window());
        frame::bar(320, "Fluxer Lite", &[Icon::Minimize, Icon::Close]);
        let mut title = Frame::new(X, 40, W, 30, tr::sign_in()).with_align(Align::Left | Align::Inside);
        title.set_label_font(Font::HelveticaBold);
        title.set_label_size(22);
        title.set_label_color(theme::TEXT);

        label(74, tr::server_field());
        let mut server = field(Input::new(X, 94, W, 34, None));
        server.set_value(&cfg.server);
        label(138, tr::user_field());
        let mut user = field(Input::new(X, 158, W, 34, None));
        user.set_value(&cfg.username);
        label(202, tr::password_field());
        let password = field(SecretInput::new(X, 222, W, 34, None));
        let mut remember = CheckButton::new(X - 2, 264, 140, 24, tr::remember());
        remember.set_label_color(theme::TEXT);
        remember.set_checked(true);
        let mut reveal = CheckButton::new(X + 144, 264, 112, 24, tr::show_password());
        reveal.set_label_color(theme::TEXT);
        let mut p = password.clone();
        reveal.set_callback(move |b| {
            p.set_type(if b.is_checked() { InputType::Normal } else { InputType::Secret });
            p.redraw();
        });
        let mut code_label = label(296, tr::code_field());
        let mut code = field(Input::new(X, 316, W, 34, None));
        code_label.hide();
        code.hide();

        let mut button = Button::new(X, 304, W, 38, tr::sign_in());
        button.set_frame(theme::SOLID);
        button.set_down_frame(theme::SOLID);
        button.set_color(theme::ACCENT);
        button.set_selection_color(theme::ACCENT);
        button.set_label_color(Color::White);
        button.set_label_font(Font::HelveticaBold);
        button.set_label_size(13);
        button.set_shortcut(fltk::enums::Shortcut::from_key(Key::Enter));
        let mut status = Frame::new(X, 350, W, 72, None).with_align(Align::Center | Align::Inside | Align::Wrap);
        status.set_label_size(12);
        status.set_label_color(theme::MUTED);
        win.end();

        button.set_callback(move |_| tx.send(Msg::LoginSubmit));
        win.set_callback(move |_| {
            if app::event() == Event::Close {
                tx.send(Msg::Quit);
            }
        });
        frame::show(&mut win, frame::BAR, 2 * frame::BUTTON + 6, false, Show::Hidden);
        win::place(win.raw_handle() as _, None);
        if how == Show::Active {
            win::restore(win.raw_handle() as _);
        }
        if how == Show::Active && !cfg.username.is_empty() {
            let mut p = password.clone();
            let _ = p.take_focus();
        }
        LoginWindow {
            win,
            server,
            user,
            password,
            remember,
            code_label,
            code,
            button,
            status,
        }
    }

    pub fn form(&self) -> Form {
        Form {
            server: self.server.value(),
            user: self.user.value().trim().to_string(),
            password: self.password.value(),
            code: self.code.value().trim().to_string(),
            remember: self.remember.is_checked(),
        }
    }

    pub fn ask_code(&mut self) {
        self.code_label.show();
        self.code.show();
        self.button.set_pos(X, 366);
        self.status.set_pos(X, 412);
        let _ = self.code.take_focus();
        self.win.redraw();
    }

    pub fn busy(&mut self, busy: bool, message: &str) {
        if busy {
            self.button.deactivate();
        } else {
            self.button.activate();
        }
        self.status.set_label(&message.replace('@', "@@"));
        self.win.redraw();
    }
}
