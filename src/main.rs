#![windows_subsystem = "windows"]

mod api;
mod app;
mod captcha;
mod config;
#[cfg(debug_assertions)]
mod demo;
mod emoji;
mod emoji_data;
mod gateway;
mod i18n;
mod images;
#[cfg(test)]
mod live_tests;
mod markdown;
mod media;
mod model;
mod taskbar;
mod tray;
mod ui;
mod win;

use fltk::app as fl;
use fltk::enums::Font;
use ui::Msg;

fn tick(tx: fl::Sender<Msg>, handle: fl::TimeoutHandle) {
    tx.send(Msg::Tick);
    fl::repeat_timeout3(1.0, handle);
}

fn main() {
    #[cfg(debug_assertions)]
    let demo = std::env::var_os("FLUXER_DEMO").is_some();
    #[cfg(not(debug_assertions))]
    let demo = false;
    // Test builds may run alongside the program in use.
    if !cfg!(debug_assertions) && tray::show_running() {
        return;
    }

    let application = fl::App::default().with_scheme(fl::Scheme::Base);
    ui::theme::install();
    fl::set_font_size(13);
    fl::set_menu_linespacing(12);
    // Segoe UI exists since Windows Vista.
    Font::set_font(Font::Helvetica, " Segoe UI");
    Font::set_font(Font::HelveticaBold, "BSegoe UI");
    Font::set_font(Font::HelveticaItalic, "ISegoe UI");
    Font::set_font(Font::HelveticaBoldItalic, "PSegoe UI");
    Font::set_font(Font::Courier, " Consolas");
    fl::set_visible_focus(false);
    // FLTK tests this only once, and the test fails with the screen locked: without it here,
    // a program started hidden could end up with jagged icons.
    fltk::draw::can_do_alpha_blending();

    let (tx, rx) = fl::channel::<Msg>();
    let mut state = app::State::new(tx);

    if demo {
        #[cfg(debug_assertions)]
        demo::load(&mut state);
    } else {
        state.start();
    }
    state.flush();
    fl::add_timeout3(1.0, move |handle| tick(tx, handle));

    while !state.quit && application.wait() {
        while let Some(msg) = rx.recv() {
            state.handle(msg);
            if state.quit {
                break;
            }
        }
        state.flush();
    }
}
