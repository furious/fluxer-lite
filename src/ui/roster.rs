//! Main window: server tab (channels) and members tab. An open channel
//! extends the window to the left, without moving the list.

use crate::i18n as tr;
use crate::config::MainSize;
use crate::ui::widgets::{self, Icon, Scroll};
use crate::ui::frame::{self, Show};
use crate::ui::{theme, Msg};
use crate::win;
use fltk::app::{self, MouseWheel, Sender};
use fltk::draw;
use fltk::enums::{Align, Color, Cursor, Event, Font, FrameType, Key};
use fltk::prelude::*;
use fltk::{frame::Frame, group::Flex, input::Input, widget::Widget, window::DoubleWindow};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const STATUSES: [&str; 4] = ["online", "idle", "dnd", "invisible"];

/// Name shown for `STATUSES[index]`.
pub fn status_label(index: usize) -> &'static str {
    [tr::online, tr::away, tr::busy, tr::invisible][index]()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Server,
    Members,
}

const TABS: [Tab; 2] = [Tab::Server, Tab::Members];

#[derive(Clone, PartialEq, Debug)]
pub enum Row {
    /// Key used to remember whether the section is collapsed.
    Section(String),
    /// Server text channel.
    Text(String),
    Group(String),
    User(String),
}

pub struct Line {
    pub row: Row,
    pub text: String,
    /// Role color of a person's name.
    pub color: Option<u32>,
    pub unread: u32,
    /// Channel with new messages, even without a mention.
    pub fresh: bool,
    /// Presence state; empty for anything that is not a person.
    pub status: &'static str,
    /// Collapsed section.
    pub closed: bool,
    /// Announcement channel.
    pub news: bool,
}

/// Avatar of people and groups in the list.
const AVATAR: i32 = 20;

impl Line {
    fn height(&self) -> i32 {
        match self.row {
            Row::Section(_) => 24,
            _ => 28,
        }
    }

    fn paint(&self, x: i32, y: i32, w: i32, hot: bool) {
        let h = self.height();
        let back = if hot { theme::HOVER } else { theme::BG };
        if hot {
            theme::rounded(x + 8, y + 1, w - 20, h - 2, 6, back);
        }
        let right = x + w - 20;
        let badge = widgets::badge(right, y + h / 2, self.unread, self.fresh);
        let left = match &self.row {
            Row::Section(_) => {
                let icon = if self.closed { Icon::Collapsed } else { Icon::Expanded };
                icon.draw(x + 20, y + h / 2, theme::MUTED);
                x + 30
            }
            Row::Text(_) => {
                let icon = if self.news { Icon::News } else { Icon::Channel };
                icon.draw(x + 24, y + h / 2, theme::MUTED);
                x + 42
            }
            Row::Group(id) | Row::User(id) => {
                let top = y + (h - AVATAR) / 2;
                widgets::avatar(x + 14, top, AVATAR, id, &self.text);
                if !self.status.is_empty() {
                    widgets::presence(x + 14, top, AVATAR, self.status, back);
                }
                x + 42
            }
        };
        let section = matches!(self.row, Row::Section(_));
        let font = if section || self.unread > 0 || self.fresh { Font::HelveticaBold } else { Font::Helvetica };
        draw::set_font(font, if section { 11 } else { 12 });
        draw::set_draw_color(if section || (self.status == "offline" && self.unread == 0) {
            theme::MUTED
        } else {
            self.color.map_or(theme::TEXT, Color::from_hex)
        });
        widgets::clipped_text(&self.text, left, y, right - badge - left - 6, h);
    }
}

#[derive(Default)]
struct ListData {
    lines: Vec<Line>,
    empty: &'static str,
    offset: i32,
    hot: Option<usize>,
    /// Channel open beside the list.
    open: Option<Row>,
    /// Point of the scroll thumb held by the mouse.
    grab: Option<i32>,
}

#[derive(Clone)]
struct List {
    widget: Widget,
    data: Rc<RefCell<ListData>>,
    tx: Sender<Msg>,
}

fn hand_cursor(widget: &Widget, hand: bool) {
    if let Some(mut w) = widget.window() {
        w.set_cursor(if hand { Cursor::Hand } else { Cursor::Default });
    }
}

impl List {
    fn new(tx: Sender<Msg>) -> Self {
        let mut list = List {
            widget: Widget::default(),
            data: Rc::default(),
            tx,
        };
        let l = list.clone();
        list.widget.draw(move |_| l.paint());
        let mut l = list.clone();
        list.widget.handle(move |_, ev| l.event(ev));
        list
    }

    fn scroll(&self) -> Scroll {
        Scroll {
            view: self.widget.h(),
            content: self.data.borrow().lines.iter().map(Line::height).sum::<i32>() + 8,
        }
    }

    /// Current offset, valid even after the window grows.
    fn offset(&self) -> i32 {
        self.data.borrow().offset.min(self.scroll().max())
    }

    fn scroll_to(&mut self, offset: i32) {
        let max = self.scroll().max();
        self.data.borrow_mut().offset = offset.clamp(0, max);
        self.widget.redraw();
    }

    fn paint(&self) {
        let (x, y, w, h) = (self.widget.x(), self.widget.y(), self.widget.w(), self.widget.h());
        let offset = self.offset();
        let d = self.data.borrow();
        draw::push_clip(x, y, w, h);
        draw::draw_rect_fill(x, y, w, h, theme::BG);
        let mut top = y - offset;
        for (i, line) in d.lines.iter().enumerate() {
            if top + line.height() > y && top < y + h {
                line.paint(x, top, w, d.hot == Some(i) || d.open.as_ref() == Some(&line.row));
            }
            top += line.height();
        }
        if d.lines.is_empty() {
            draw::set_font(Font::Helvetica, 12);
            draw::set_draw_color(theme::MUTED);
            draw::draw_text2(d.empty, x + 16, y + 24, w - 32, 40, Align::Center | Align::Wrap);
        }
        self.scroll().paint(x + w, y, offset);
        draw::pop_clip();
    }

    fn at_mouse(&self) -> Option<usize> {
        if !app::event_inside_widget(&self.widget) {
            return None;
        }
        let mut y = app::event_y() - self.widget.y() + self.offset();
        for (i, line) in self.data.borrow().lines.iter().enumerate() {
            if y < line.height() {
                return Some(i);
            }
            y -= line.height();
        }
        None
    }

    fn set_hot(&mut self, hot: Option<usize>) {
        let before = std::mem::replace(&mut self.data.borrow_mut().hot, hot);
        if before != hot {
            self.widget.redraw();
        }
    }

    fn event(&mut self, ev: Event) -> bool {
        let y = app::event_y() - self.widget.y();
        match ev {
            Event::Enter | Event::Move => {
                let at = self.at_mouse();
                self.set_hot(at);
                hand_cursor(&self.widget, at.is_some());
            }
            Event::Leave => {
                self.set_hot(None);
                hand_cursor(&self.widget, false);
            }
            Event::MouseWheel => {
                let step = match app::event_dy() {
                    MouseWheel::Up => -66,
                    MouseWheel::Down => 66,
                    _ => 0,
                };
                let offset = self.offset();
                self.scroll_to(offset + step);
                let at = self.at_mouse();
                self.set_hot(at);
            }
            Event::Push => {
                let scroll = self.scroll();
                let on_bar = app::event_x() >= self.widget.x() + self.widget.w() - Scroll::WIDTH;
                let grab = (on_bar && scroll.max() > 0).then(|| scroll.grab(self.offset(), y));
                self.data.borrow_mut().grab = grab;
            }
            Event::Drag => {
                let grab = self.data.borrow().grab;
                if let Some(grab) = grab {
                    let offset = self.scroll().offset(y - grab);
                    self.scroll_to(offset);
                }
            }
            Event::Released => {
                let dragged = self.data.borrow_mut().grab.take().is_some();
                if let Some(i) = self.at_mouse().filter(|_| !dragged) {
                    let row = self.data.borrow().lines[i].row.clone();
                    self.tx.send(if app::event_mouse_button() == app::MouseButton::Right {
                        Msg::RosterMenu(row)
                    } else {
                        Msg::RosterOpen(row)
                    });
                }
            }
            _ => return false,
        }
        true
    }

    /// Arrows and Enter, received by the search box.
    fn key(&mut self, key: Key) -> bool {
        let is_item = |l: &Line| !matches!(l.row, Row::Section(_));
        let (target, top, bottom) = {
            let d = self.data.borrow();
            let target = match key {
                Key::Down => {
                    let from = d.hot.map_or(0, |i| i + 1);
                    (from..d.lines.len()).find(|&i| is_item(&d.lines[i]))
                }
                Key::Up => (0..d.hot.unwrap_or(0)).rev().find(|&i| is_item(&d.lines[i])),
                Key::Enter | Key::KPEnter => {
                    let hot = d.hot.map(|i| &d.lines[i]);
                    if let Some(line) = hot.or_else(|| d.lines.iter().find(|l| is_item(l))) {
                        self.tx.send(Msg::RosterOpen(line.row.clone()));
                    }
                    return true;
                }
                _ => return false,
            };
            let Some(i) = target else { return true };
            let top: i32 = d.lines[..i].iter().map(Line::height).sum();
            (i, top, top + d.lines[i].height())
        };
        self.set_hot(Some(target));
        let offset = self.offset().min(top).max(bottom - self.widget.h());
        self.scroll_to(offset);
        true
    }

    fn fill(&mut self, lines: Vec<Line>, empty: &'static str) {
        {
            let mut d = self.data.borrow_mut();
            let hot = d.hot.and_then(|i| d.lines.get(i)).map(|l| l.row.clone());
            d.hot = hot.and_then(|row| lines.iter().position(|l| l.row == row));
            d.lines = lines;
            d.empty = empty;
        }
        let offset = self.offset();
        self.scroll_to(offset);
    }
}

#[derive(Default)]
struct Profile {
    id: String,
    name: String,
    status: usize,
    /// Connection notice, in place of the status.
    notice: String,
}

impl Profile {
    fn paint(&self, w: &Widget) {
        const SIZE: i32 = 30;
        let (x, y) = (w.x() + 14, w.y() + (w.h() - SIZE) / 2);
        draw::draw_rect_fill(w.x(), w.y(), w.w(), w.h(), theme::BG);
        let (mut status, mut label) = (STATUSES[self.status], status_label(self.status));
        if !self.notice.is_empty() {
            (status, label) = ("offline", &self.notice);
        }
        widgets::avatar(x, y, SIZE, &self.id, &self.name);
        widgets::presence(x, y, SIZE, status, theme::BG);
        let left = x + SIZE + 10;
        let room = w.x() + w.w() - left - 4;
        draw::set_font(Font::HelveticaBold, 13);
        draw::set_draw_color(theme::TEXT);
        widgets::clipped_text(&self.name, left, y - 1, room, 17);
        draw::set_font(Font::Helvetica, 11);
        draw::set_draw_color(theme::MUTED);
        widgets::clipped_text(label, left, y + 16, room, 14);
    }
}

/// Smallest width of the channel part.
const DOCK: i32 = 300;
/// Distance between the window and the screen corner.
const MARGIN: i32 = 8;
const MIN: (i32, i32) = (210, 300);

pub struct Roster {
    pub win: DoubleWindow,
    bar: Flex,
    root: Flex,
    /// Receives the open channel; hidden when there is none.
    pub dock: Flex,
    line: Frame,
    side: Flex,
    pub filter: Input,
    profile: Rc<RefCell<Profile>>,
    tab: Rc<Cell<Tab>>,
    unread: Rc<Cell<[(u32, bool); 2]>>,
    list: List,
    /// Width of the channel part the next time one is opened.
    channel: i32,
}

impl Roster {
    pub fn new(how: Show, size: MainSize, tx: Sender<Msg>) -> Self {
        let (w, h) = (size.list.max(MIN.0), size.height.max(MIN.1));
        let mut win = frame::window(w, h, "Fluxer Lite");
        let mut root = Flex::new(1, 1, w - 2, h - 2, None).row();
        root.set_pad(0);
        let mut dock = Flex::default().column();
        dock.end();
        dock.hide();
        let mut line = Frame::default();
        line.set_frame(FrameType::FlatBox);
        line.set_color(theme::BORDER);
        line.hide();
        root.fixed(&line, 1);
        let mut column = Flex::default().column();
        column.set_pad(0);

        let bar = frame::bar(w, "Fluxer Lite", &[Icon::Minimize, Icon::Close]);

        let mut header = Flex::default().row();
        header.set_margins(0, 2, 4, 4);
        header.set_pad(0);
        let mut me = Widget::default();
        me.set_tooltip(tr::profile_tip());
        let mut group = widgets::icon_button(Icon::Plus, tr::new_group());
        let mut toggle = widgets::icon_button(Icon::Theme, tr::theme_tip());
        let mut settings = widgets::icon_button(Icon::Settings, tr::settings());
        for b in [&group, &toggle, &settings] {
            header.fixed(b, 28);
        }
        header.end();

        let mut tabs = Widget::default();

        let mut search = Flex::default().row();
        search.set_margins(10, 8, 10, 4);
        let mut filter = widgets::search_field(tr::search());
        search.end();

        let list = List::new(tx);

        column.fixed(&bar, frame::BAR);
        column.fixed(&header, 42);
        column.fixed(&tabs, 32);
        column.fixed(&search, 40);
        column.end();
        root.end();
        win.end();
        win.resizable(&root);
        win.size_range(MIN.0, MIN.1, 0, 0);

        let profile = Rc::new(RefCell::new(Profile::default()));
        let p = profile.clone();
        me.draw(move |w| p.borrow().paint(w));
        me.handle(move |w, ev| match ev {
            Event::Enter | Event::Leave => {
                hand_cursor(w, ev == Event::Enter);
                true
            }
            Event::Push => true,
            Event::Released => {
                tx.send(Msg::Profile);
                true
            }
            _ => false,
        });

        let tab = Rc::new(Cell::new(Tab::Server));
        let unread = Rc::new(Cell::new([(0, false); 2]));
        let (current, counts) = (tab.clone(), unread.clone());
        tabs.draw(move |w| {
            let (x, y, h, half) = (w.x(), w.y(), w.h(), w.w() / 2);
            draw::draw_rect_fill(x, y, w.w(), h, theme::BG);
            draw::draw_rect_fill(x, y + h - 1, w.w(), 1, theme::BORDER);
            for (i, tab) in TABS.into_iter().enumerate() {
                let label = match tab {
                    Tab::Server => tr::server_tab(),
                    Tab::Members => tr::members_tab(),
                };
                let left = x + half * i as i32;
                let active = current.get() == tab;
                let (count, fresh) = counts.get()[i];
                let badge = widgets::badge(left + half - 10, y + h / 2, count, fresh);
                draw::set_font(Font::HelveticaBold, 13);
                draw::set_draw_color(if active { theme::TEXT } else { theme::MUTED });
                draw::draw_text2(label, left, y, half - badge, h, Align::Center);
                if active {
                    draw::draw_rect_fill(left + 12, y + h - 2, half - 24, 2, theme::ACCENT);
                }
            }
        });
        let current = tab.clone();
        let (mut f, mut l) = (filter.clone(), list.clone());
        tabs.handle(move |w, ev| match ev {
            Event::Enter | Event::Leave => {
                hand_cursor(w, ev == Event::Enter);
                true
            }
            Event::Push => {
                let chosen = TABS[usize::from(app::event_x() >= w.x() + w.w() / 2)];
                if current.replace(chosen) != chosen {
                    f.set_value("");
                    f.redraw();
                    l.set_hot(None);
                    l.scroll_to(0);
                    w.redraw();
                    tx.send(Msg::RosterChanged);
                }
                true
            }
            _ => false,
        });

        group.set_callback(move |_| tx.send(Msg::NewGroup));
        toggle.set_callback(move |_| tx.send(Msg::ToggleTheme));
        settings.set_callback(move |_| tx.send(Msg::Settings));
        filter.set_trigger(fltk::enums::CallbackTrigger::Changed);
        filter.set_callback(move |f| {
            f.redraw();
            tx.send(Msg::RosterChanged);
        });
        let mut l = list.clone();
        filter.handle(move |_, ev| ev == Event::KeyDown && l.key(app::event_key()));
        win.set_callback(move |_| {
            if app::event() == Event::Close {
                tx.send(Msg::CloseMain);
            }
        });
        frame::show(&mut win, frame::BAR, 2 * frame::BUTTON + 6, true, Show::Hidden);
        frame::no_maximize(&win);
        win::place(win.raw_handle() as _, Some(MARGIN));
        if how == Show::Active {
            win::restore(win.raw_handle() as _);
            let _ = filter.take_focus();
        }

        Roster {
            win,
            bar,
            root,
            dock,
            line,
            side: column,
            filter,
            profile,
            tab,
            unread,
            list,
            channel: size.channel.max(DOCK),
        }
    }

    /// Current measurements, to reopen the same way.
    pub fn size(&self) -> MainSize {
        MainSize {
            list: self.side.w() + 2,
            channel: if self.dock.visible() { self.dock.w() } else { self.channel },
            height: self.win.h(),
        }
    }

    /// Server name, in the top bar.
    pub fn set_title(&mut self, name: &str) {
        // The title comes right after the icon.
        let Some(mut title) = self.bar.child(1) else { return };
        let name = name.replace('@', "@@");
        if title.label() != name {
            title.set_label(&name);
            self.win.redraw();
        }
    }

    pub fn to_corner(&mut self) {
        win::place(self.win.raw_handle() as _, Some(MARGIN));
    }

    /// Extends the window to show the channel built in `dock`, or collapses it.
    pub fn set_open(&mut self, channel: Option<&str>) {
        self.list.data.borrow_mut().open = channel.map(|id| Row::Text(id.into()));
        let open = channel.is_some();
        if open != self.dock.visible() {
            let side = self.side.w();
            let extra = if open { self.channel + 1 } else { 0 };
            if open {
                self.dock.show();
                self.line.show();
                self.root.fixed(&self.side, side);
                frame::set_gap(&self.win, side + 2, frame::BUTTON + 6);
            } else {
                self.channel = self.dock.w();
                self.dock.hide();
                self.line.hide();
                self.root.fixed(&self.side, 0);
                frame::set_gap(&self.win, 0, 0);
            }
            let min = if open { side + 3 + DOCK } else { MIN.0 };
            self.win.size_range(min, MIN.1, 0, 0);
            let width = (side + 2 + extra) as f32 * self.win.pixels_per_unit();
            win::set_width(self.win.raw_handle() as _, width.round() as i32);
        }
        self.root.layout();
        self.dock.layout();
        self.win.redraw();
    }

    pub fn tab(&self) -> Tab {
        self.tab.get()
    }

    pub fn set_user(&mut self, id: &str, name: &str) {
        {
            let mut p = self.profile.borrow_mut();
            p.id = id.into();
            p.name = name.into();
        }
        self.win.redraw();
    }

    pub fn set_status(&mut self, index: usize) {
        self.profile.borrow_mut().status = index;
        self.win.redraw();
    }

    /// Temporary notice under the name; empty shows the status again.
    pub fn set_notice(&mut self, text: &str) {
        self.profile.borrow_mut().notice = text.into();
        self.win.redraw();
    }

    /// `unread` brings the counter of each tab and whether it has news.
    pub fn fill(&mut self, lines: Vec<Line>, unread: [(u32, bool); 2]) {
        let empty = if !self.filter.value().trim().is_empty() {
            tr::nothing_found()
        } else if self.tab() == Tab::Server {
            tr::no_channels()
        } else {
            tr::nobody()
        };
        self.list.fill(lines, empty);
        if self.unread.replace(unread) != unread {
            self.win.redraw();
        }
    }
}
