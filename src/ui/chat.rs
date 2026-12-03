//! Conversation: history, toolbar and text box. Occupies its own window
//! or, for server channels, part of the main window.

use crate::i18n as tr;
use crate::model::Asset;
use crate::ui::chatview::{Action, ChatView};
use crate::ui::picker::{Pick, Picker};
use crate::ui::suggest::{self, Suggest};
use crate::ui::widgets::{self, Icon};
use crate::ui::frame::{self, Show};
use crate::ui::{theme, Msg};
use fltk::app::{self, Sender};
use fltk::enums::{Align, Event, Font, FrameType, Key, Shortcut};
use fltk::prelude::*;
use fltk::{button::Button, frame::Frame, group::Flex, input::MultilineInput};
use fltk::{widget::Widget, window::DoubleWindow};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

#[derive(Clone)]
pub enum ChatCmd {
    View(Action),
    Send,
    Attach,
    /// Shows or hides the emoji list.
    Emoji,
    Pick(Pick),
    /// The text or cursor changed: updates the suggested emotes.
    Suggest,
    /// Suggested emote that was chosen.
    Complete(String),
    Files(Vec<PathBuf>),
    PasteImage(Vec<u8>, u32, u32, u8),
    Typed,
    CancelReply,
    GroupMenu,
    /// Hides the emoji lists or, without them, closes the conversation.
    Escape,
    Close,
}

pub struct ChatWindow {
    /// Window that contains the conversation.
    pub win: DoubleWindow,
    pub body: Flex,
    /// Inside the main window.
    pub docked: bool,
    pub view: ChatView,
    pub input: MultilineInput,
    picker: Picker,
    suggest: Suggest,
    /// Message that will receive the reaction picked in the emoji list.
    pub react: Option<String>,
    status: Frame,
    cancel: Button,
    /// Notice line, above the text box.
    notice: Flex,
    /// Message being replied to: (id, label).
    pub reply: Option<(String, String)>,
    /// Message being edited: (id, text that was in the box before).
    pub editing: Option<(String, String)>,
    /// Upload or download progress.
    pub activity: String,
    pub typing_sent: Option<Instant>,
}

/// File paths dropped on the window; empty if the text is not only files.
fn dropped_files(text: &str) -> Vec<PathBuf> {
    let files: Vec<PathBuf> = text
        .lines()
        .map(|l| PathBuf::from(l.trim().trim_start_matches("file://")))
        .collect();
    if !files.is_empty() && files.iter().all(|f| f.is_file()) {
        files
    } else {
        Vec::new()
    }
}

fn tool(icon: Icon, tip: &str, tx: Sender<Msg>, channel: &str, cmd: ChatCmd) -> Button {
    let mut b = widgets::icon_button(icon, tip);
    let channel = channel.to_string();
    b.set_callback(move |_| tx.send(Msg::Chat(channel.clone(), cmd.clone())));
    b
}

impl ChatWindow {
    pub const SIZE: (i32, i32) = (440, 420);

    pub fn new(channel: &str, title: &str, is_group: bool, at: (i32, i32), how: Show, tx: Sender<Msg>) -> Self {
        let (w, h) = Self::SIZE;
        let mut win = frame::window(w, h, &tr::chat_window(title));
        win.set_pos(at.0, at.1);
        let body = Flex::new(1, 1, w - 2, h - 2, None);
        let mut this = Self::build(win.clone(), body, false, channel, title, is_group, tx);
        win.end();
        win.resizable(&this.body);
        win.size_range(360, 300, 0, 0);

        let id = channel.to_string();
        win.set_callback(move |_| {
            if app::event() == Event::Close {
                tx.send(Msg::Chat(id.clone(), ChatCmd::Close));
            } else if app::event_key() == Key::Escape {
                tx.send(Msg::Chat(id.clone(), ChatCmd::Escape));
            }
        });

        let buttons = (3 + i32::from(is_group)) * frame::BUTTON + 6;
        frame::show(&mut win, frame::BAR, buttons, true, how);
        this.view.relayout();
        if how == Show::Active {
            let _ = this.input.take_focus();
        }
        this
    }

    /// Builds the conversation in the current group, which is part of window `win`.
    pub fn docked(win: DoubleWindow, channel: &str, title: &str, tx: Sender<Msg>) -> Self {
        Self::build(win, Flex::default(), true, channel, title, false, tx)
    }

    fn build(
        win: DoubleWindow,
        body: Flex,
        docked: bool,
        channel: &str,
        title: &str,
        is_group: bool,
        tx: Sender<Msg>,
    ) -> Self {
        let mut column = body.column();
        column.set_pad(0);

        let mut header = Flex::default().row();
        header.set_margins(12, 1, 4, 1);
        header.set_pad(0);
        let mut name = Frame::default().with_align(Align::Left | Align::Inside | Align::Clip);
        name.set_label(&title.replace('@', "@@"));
        name.set_label_font(Font::HelveticaBold);
        name.set_label_size(13);
        name.set_label_color(theme::TEXT);
        if is_group {
            let b = tool(Icon::More, tr::group_menu_tip(), tx, channel, ChatCmd::GroupMenu);
            header.fixed(&b, frame::BUTTON);
        }
        if docked {
            let b = tool(Icon::Close, tr::close_channel(), tx, channel, ChatCmd::Close);
            header.fixed(&b, frame::BUTTON);
        } else {
            frame::add_buttons(&mut header, &[Icon::Minimize, Icon::Maximize, Icon::Close]);
        }
        header.end();
        let mut line = Frame::default();
        line.set_frame(FrameType::FlatBox);
        line.set_color(theme::BORDER);

        let canvas = Widget::default();

        let mut notice = Flex::default().row();
        notice.set_margins(12, 0, 10, 0);
        let mut status = Frame::default().with_align(Align::Left | Align::Inside | Align::Clip);
        status.set_label_size(11);
        status.set_label_color(theme::MUTED);
        let mut cancel = tool(Icon::Close, tr::cancel_reply(), tx, channel, ChatCmd::CancelReply);
        cancel.hide();
        notice.fixed(&cancel, 22);
        notice.end();

        let picker = Picker::new(channel, tx);
        let suggest = Suggest::new(channel, tx);

        let mut entry = Flex::default().row();
        entry.set_margins(6, 0, 6, 8);
        entry.set_pad(2);
        let attach = tool(
            Icon::Plus,
            tr::attach_tip(),
            tx,
            channel,
            ChatCmd::Attach,
        );
        let mut input = widgets::field(MultilineInput::default());
        input.set_wrap(true);
        let emoji = tool(Icon::Smile, tr::emoji_tip(), tx, channel, ChatCmd::Emoji);
        let send = tool(Icon::Send, tr::send_tip(), tx, channel, ChatCmd::Send);
        for b in [&attach, &emoji, &send] {
            entry.fixed(b, 34);
        }
        entry.end();

        column.fixed(&header, frame::BAR);
        column.fixed(&line, 1);
        column.fixed(&notice, 18);
        column.fixed(&entry, 52);
        column.end();

        let id = channel.to_string();
        let view = ChatView::new(canvas, move |a| {
            tx.send(Msg::Chat(id.clone(), ChatCmd::View(a)))
        });

        let id = channel.to_string();
        let dragging = Rc::new(Cell::new(false));
        let mut suggested = suggest.clone();
        // Without this, the field would also use the keys handled here.
        input.super_handle_first(false);
        input.handle(move |i, ev| match ev {
            Event::KeyDown => {
                let key = app::event_key();
                if suggested.key(key) {
                    return true;
                }
                if (key == Key::Enter || key == Key::KPEnter) && !app::event_state().contains(Shortcut::Shift) {
                    tx.send(Msg::Chat(id.clone(), ChatCmd::Send));
                    return true;
                }
                if key == Key::Escape {
                    tx.send(Msg::Chat(id.clone(), ChatCmd::Escape));
                    return true;
                }
                if app::event_state().contains(Shortcut::Ctrl)
                    && key == Key::from_char('v')
                    && !app::clipboard_contains(app::ClipboardContent::Text)
                    && app::clipboard_contains(app::ClipboardContent::Image)
                {
                    app::paste_image(i);
                    return true;
                }
                false
            }
            Event::KeyUp => {
                // These keys act on the suggestion list, without changing the text.
                let key = app::event_key();
                if ![Key::Up, Key::Down, Key::Enter, Key::KPEnter, Key::Tab, Key::Escape].contains(&key) {
                    tx.send(Msg::Chat(id.clone(), ChatCmd::Suggest));
                }
                if !i.value().is_empty() {
                    tx.send(Msg::Chat(id.clone(), ChatCmd::Typed));
                }
                false
            }
            Event::DndEnter | Event::DndDrag | Event::DndLeave => true,
            Event::DndRelease => {
                dragging.set(true);
                true
            }
            Event::Paste => {
                if dragging.replace(false) {
                    let files = dropped_files(&app::event_text());
                    if !files.is_empty() {
                        tx.send(Msg::Chat(id.clone(), ChatCmd::Files(files)));
                        return true;
                    }
                    return false;
                }
                if let Some(app::ClipboardEvent::Image(Some(img))) = app::event_clipboard() {
                    let cmd = ChatCmd::PasteImage(
                        img.to_rgb_data(),
                        img.data_w() as u32,
                        img.data_h() as u32,
                        img.depth() as u8,
                    );
                    tx.send(Msg::Chat(id.clone(), cmd));
                    return true;
                }
                false
            }
            _ => false,
        });

        ChatWindow {
            win,
            body: column,
            docked,
            view,
            input,
            picker,
            suggest,
            react: None,
            status,
            cancel,
            notice,
            reply: None,
            editing: None,
            activity: String::new(),
            typing_sent: None,
        }
    }

    pub fn set_status(&mut self, typing: &str) {
        let text = if self.editing.is_some() {
            tr::editing_message().to_string()
        } else if let Some((_, label)) = &self.reply {
            tr::replying_to(label)
        } else if !self.activity.is_empty() {
            self.activity.clone()
        } else {
            typing.to_string()
        };
        // '@' starts a symbol in FLTK labels.
        let text = text.replace('@', "@@");
        if self.status.label() != text {
            self.status.set_label(&text);
            self.notice.redraw();
            self.win.redraw();
        }
        let pending = self.reply.is_some() || self.editing.is_some();
        if pending != self.cancel.visible() {
            if pending {
                self.cancel.show();
            } else {
                self.cancel.hide();
            }
            self.notice.layout();
            self.win.redraw();
        }
    }

    pub fn picking(&self) -> bool {
        self.picker.widget.visible()
    }

    /// Shows the emojis between the history and the text box.
    pub fn open_picker(&mut self, emotes: Vec<Asset>, stickers: Vec<Asset>, react: Option<String>) {
        self.picker.fill(emotes, stickers, react.is_some());
        self.react = react;
        self.suggest(Vec::new());
        let height = (self.body.h() / 2 - 20).clamp(120, 250);
        self.body.fixed(&self.picker.widget, height);
        self.picker.widget.show();
        self.relayout();
    }

    pub fn close_picker(&mut self) {
        if self.picking() {
            self.react = None;
            self.picker.widget.hide();
            self.relayout();
        }
    }

    /// Puts a message in the text box to be changed.
    pub fn edit(&mut self, message: String, content: &str) {
        self.cancel_edit();
        self.reply = None;
        self.editing = Some((message, self.input.value()));
        self.replace_text(content);
    }

    /// Leaves editing, bringing back what was in the text box. Returns whether it was editing.
    pub fn cancel_edit(&mut self) -> bool {
        let Some((_, draft)) = self.editing.take() else { return false };
        self.replace_text(&draft);
        true
    }

    fn replace_text(&mut self, text: &str) {
        self.suggest(Vec::new());
        self.input.set_value(text);
        let _ = self.input.set_position(text.len() as i32);
        let _ = self.input.take_focus();
    }

    /// Emote name being typed.
    pub fn emote_query(&self) -> Option<String> {
        let text = self.input.value();
        suggest::query(&text, self.input.position().max(0) as usize).map(|(_, name)| name.to_lowercase())
    }

    pub fn suggesting(&self) -> bool {
        self.suggest.widget.visible()
    }

    /// Shows the suggested emotes above the text box; none hides the list.
    pub fn suggest(&mut self, list: Vec<Asset>) {
        let show = !list.is_empty();
        let Some(height) = self.suggest.fill(list) else { return };
        if show {
            self.close_picker();
            self.body.fixed(&self.suggest.widget, height);
            self.suggest.widget.show();
        } else {
            self.suggest.widget.hide();
        }
        self.relayout();
    }

    /// Replaces what was typed with the chosen emote.
    pub fn complete(&mut self, name: &str) {
        let mut text = self.input.value();
        let cursor = self.input.position().max(0) as usize;
        if let Some((start, _)) = suggest::query(&text, cursor) {
            let emote = format!(":{name}: ");
            text.replace_range(start..cursor, &emote);
            self.input.set_value(&text);
            let _ = self.input.set_position((start + emote.len()) as i32);
        }
        self.suggest(Vec::new());
        let _ = self.input.take_focus();
    }

    fn relayout(&mut self) {
        self.body.layout();
        self.win.redraw();
    }

    pub fn insert(&mut self, text: &str) {
        let pos = self.input.position();
        let mut value = self.input.value();
        let at = (pos.max(0) as usize).min(value.len());
        if value.is_char_boundary(at) {
            value.insert_str(at, text);
            self.input.set_value(&value);
            let _ = self.input.set_position((at + text.len()) as i32);
        }
        let _ = self.input.take_focus();
    }
}
