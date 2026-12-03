//! User picking and questions.

use crate::i18n as tr;
use crate::config::Config;
use crate::ui::frame::{self, Show};
use crate::ui::theme;
use crate::ui::widgets::{self, Icon};
use fltk::app;
use fltk::enums::{Align, Color, Font, Key, Shortcut};
use fltk::menu::Choice;
use fltk::prelude::*;
use fltk::{browser::CheckBrowser, button::Button, button::CheckButton, draw, frame::Frame, input::Input, window::DoubleWindow};
use std::cell::Cell;
use std::rc::Rc;

/// Footer buttons of a dialog: the confirm one and, if any, "Cancel".
/// The result becomes `true` when the user confirms.
fn footer(win: &DoubleWindow, ok: &str, cancel: bool) -> Rc<Cell<bool>> {
    const W: i32 = 96;
    const H: i32 = 32;
    let (right, y) = (win.w() - 16 - W, win.h() - 16 - H);
    let accepted = Rc::new(Cell::new(false));
    if cancel {
        let mut b = Button::new(right - W - 8, y, W, H, tr::cancel());
        b.set_color(theme::BG);
        b.set_selection_color(theme::HOVER);
        b.set_label_color(theme::TEXT);
        b.set_label_size(13);
        let mut w = win.clone();
        b.set_callback(move |_| w.hide());
    }
    let mut b = Button::new(right, y, W, H, None);
    b.set_label(ok);
    b.set_frame(theme::SOLID);
    b.set_down_frame(theme::SOLID);
    b.set_color(theme::ACCENT);
    b.set_selection_color(theme::ACCENT);
    b.set_label_color(Color::White);
    b.set_label_font(Font::HelveticaBold);
    b.set_label_size(13);
    b.set_shortcut(Shortcut::from_key(Key::Enter));
    let (mut w, done) = (win.clone(), accepted.clone());
    b.set_callback(move |_| {
        done.set(true);
        w.hide();
    });
    accepted
}

fn run_modal(win: &mut DoubleWindow) {
    win.make_modal(true);
    frame::show(win, frame::BAR, frame::BUTTON + 6, false, Show::Active);
    while win.shown() && app::wait() {}
}

/// Message with an optional text field. Returns the text if confirmed.
fn ask(message: &str, value: Option<&str>, ok: &str, cancel: bool) -> Option<String> {
    const W: i32 = 360;
    draw::set_font(Font::Helvetica, 13);
    let (_, text_h) = draw::wrap_measure(message, W - 32, false);
    let text_h = text_h.clamp(20, 420);
    let input_h = if value.is_some() { 42 } else { 0 };
    let mut win = frame::window(W, frame::BAR + 10 + text_h + input_h + 66, "Fluxer Lite");
    frame::bar(W, "Fluxer Lite", &[Icon::Close]);
    let mut text = Frame::new(16, frame::BAR + 8, W - 32, text_h, None)
        .with_align(Align::Left | Align::Top | Align::Inside | Align::Wrap | Align::Clip);
    // '@' starts a symbol in FLTK labels.
    text.set_label(&message.replace('@', "@@"));
    text.set_label_color(theme::TEXT);
    text.set_label_size(13);
    let input = value.map(|v| {
        let mut i = widgets::field(Input::new(16, frame::BAR + 14 + text_h, W - 32, 34, None));
        i.set_value(v);
        i
    });
    let accepted = footer(&win, ok, cancel);
    win.end();
    if let Some(mut i) = input.clone() {
        let _ = i.take_focus();
    }
    run_modal(&mut win);
    let result = accepted
        .get()
        .then(|| input.map(|i| i.value()).unwrap_or_default());
    DoubleWindow::delete(win);
    result
}

pub fn alert(message: &str) {
    ask(message, None, tr::ok(), false);
}

pub fn confirm(question: &str, yes: &str) -> bool {
    ask(question, None, yes, true).is_some()
}

pub fn prompt(question: &str, value: &str) -> Option<String> {
    ask(question, Some(value), tr::save(), true)
}

/// Options for a new DM without an open window (`Config::popup`).
pub const POPUPS: [Option<Show>; 3] = [Some(Show::Minimized), Some(Show::Behind), None];

/// Edits the preferences and whether the program starts with Windows.
pub fn settings(cfg: &mut Config, autostart: &mut bool) -> bool {
    const W: i32 = 340;
    const ROW: i32 = 28;
    let mut options = [
        (tr::dark_theme(), &mut cfg.dark),
        (tr::show_photos(), &mut cfg.photos),
        (tr::notifications(), &mut cfg.notifications),
        (tr::sound(), &mut cfg.sound),
        (tr::close_hides(), &mut cfg.close_hides),
        (tr::autostart(), autostart),
    ];
    let top = frame::BAR + 8;
    let below = top + options.len() as i32 * ROW + 8;
    let mut win = frame::window(W, below + 182, tr::settings());
    frame::bar(W, tr::settings(), &[Icon::Close]);
    let checks: Vec<CheckButton> = options
        .iter()
        .enumerate()
        .map(|(i, (label, value))| {
            let mut c = CheckButton::new(14, top + i as i32 * ROW, W - 28, ROW, None);
            c.set_label(&format!(" {label}"));
            c.set_label_color(theme::TEXT);
            c.set_label_size(13);
            c.set_checked(**value);
            c
        })
        .collect();
    let mut label = Frame::new(16, below, W - 32, 18, tr::on_direct_message())
        .with_align(Align::Left | Align::Inside);
    label.set_label_size(12);
    label.set_label_color(theme::MUTED);
    let mut popup = Choice::new(16, below + 22, W - 32, 30, None);
    popup.set_color(theme::PANEL);
    popup.set_text_color(theme::TEXT);
    popup.set_text_size(13);
    popup.set_selection_color(theme::ACCENT);
    for text in [tr::popup_minimized(), tr::popup_behind(), tr::popup_none()] {
        popup.add_choice(text);
    }
    popup.set_value(cfg.popup.clamp(0, POPUPS.len() as i32 - 1));
    let mut label = Frame::new(16, below + 58, W - 32, 18, tr::language()).with_align(Align::Left | Align::Inside);
    label.set_label_size(12);
    label.set_label_color(theme::MUTED);
    let mut language = Choice::new(16, below + 80, W - 32, 30, None);
    language.set_color(theme::PANEL);
    language.set_text_color(theme::TEXT);
    language.set_text_size(13);
    language.set_selection_color(theme::ACCENT);
    // The first choice is the empty code: follow Windows.
    language.add_choice(tr::language_auto());
    for (_, lang) in tr::LANGUAGES {
        language.add_choice(tr::name(lang));
    }
    let current = tr::LANGUAGES.iter().position(|l| l.0 == cfg.language);
    language.set_value(current.map_or(0, |i| i as i32 + 1));
    let accepted = footer(&win, tr::save(), true);
    win.end();
    run_modal(&mut win);
    if accepted.get() {
        for ((_, value), check) in options.iter_mut().zip(&checks) {
            **value = check.is_checked();
        }
        cfg.popup = popup.value();
        let chosen = usize::try_from(language.value() - 1).ok().and_then(|i| tr::LANGUAGES.get(i));
        cfg.language = chosen.map_or_else(String::new, |l| l.0.to_string());
    }
    DoubleWindow::delete(win);
    accepted.get()
}

/// List with checkboxes. Returns the checked ids.
pub fn pick_users(title: &str, users: &[(String, String)]) -> Option<Vec<String>> {
    const W: i32 = 300;
    const H: i32 = 420;
    let mut win = frame::window(W, H, title);
    frame::bar(W, title, &[Icon::Close]);
    let mut list = CheckBrowser::new(16, frame::BAR + 6, W - 32, H - frame::BAR - 70, None);
    list.set_color(theme::PANEL);
    list.set_text_color(theme::TEXT);
    list.set_text_size(13);
    for (_, name) in users {
        list.add(name, false);
    }
    let accepted = footer(&win, tr::ok(), true);
    win.end();
    run_modal(&mut win);
    let chosen: Vec<String> = users
        .iter()
        .enumerate()
        .filter(|(i, _)| accepted.get() && list.checked(*i as i32 + 1))
        .map(|(_, (id, _))| id.clone())
        .collect();
    DoubleWindow::delete(win);
    (!chosen.is_empty()).then_some(chosen)
}
