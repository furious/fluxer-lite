//! Conversation history area: a hand-drawn widget, with line wrapping,
//! color emojis, thumbnails, links and reactions.

use crate::i18n as tr;
use crate::emoji;
use crate::markdown::{self, Block, Kind, Span};
use crate::model::{Attachment, Message, ReactionEmoji};
use crate::ui::picture::Picture;
use crate::ui::{photos, theme};
use crate::ui::widgets::{self, Icon, Scroll};
use fltk::app::{self, MouseWheel};
use fltk::enums::{Align, Color, ColorDepth, Cursor, Event, Font};
use fltk::image::RgbImage;
use fltk::prelude::*;
use fltk::{draw, widget::Widget};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

const PAD: i32 = 12;
/// Margin on the left and right of the messages.
const SIDE: i32 = 18;
/// Height of the separator between days.
const DAY: i32 = 28;
/// Height of the line that shows the message being replied to, and its picture.
const REPLY: i32 = 20;
const MINI: i32 = 14;
/// How long a message reached through a reply stays highlighted, in seconds.
const FLASH: f64 = 2.0;
const AVATAR: i32 = 22;
const INDENT: i32 = AVATAR + 8;
const SIZE: i32 = 12;
const LINE: i32 = 17;
const EMOJI: i32 = 16;
const THUMB_W: i32 = 320;
const THUMB_H: i32 = 240;
const STICKER: i32 = 112;
/// Card of a file without a preview.
const FILE_W: i32 = 320;
const FILE_H: i32 = 44;

/// Message already prepared for display.
pub struct Entry {
    pub msg: Message,
    pub author: String,
    /// Role color of the author's name.
    pub color: Option<u32>,
    pub mine: bool,
    /// Date written out; a separator marks where it changes.
    pub day: String,
    pub time: String,
    pub body: String,
    /// System notice: `body` is a sentence that starts with the author.
    pub notice: bool,
    pub quote: Option<Quote>,
}

/// Message being replied to, as shown above the reply.
pub struct Quote {
    pub id: String,
    pub author_id: String,
    pub author: String,
    pub color: Option<u32>,
    pub text: String,
    /// There is no text: `text` only says what the message carries.
    pub media: bool,
}

#[derive(Clone)]
pub enum Action {
    LoadOlder,
    NeedImage(String),
    OpenLink(String),
    Download(Attachment),
    /// Shows an image or a video in its own window.
    OpenMedia(Attachment),
    /// Goes to the message a reply points to.
    Jump(String),
    /// Reveals the spoilers of a message.
    Reveal(String),
    ToggleReaction(String, ReactionEmoji, bool),
    /// Right click on a message.
    Menu(String),
}

enum ImageState {
    Pending,
    Ready(Picture),
    Failed,
}

/// Appearance of a run of text.
#[derive(Clone)]
struct Look {
    font: Font,
    size: i32,
    color: Color,
    back: Option<Color>,
    underline: bool,
    strike: bool,
    /// Replaces emojis with images.
    emoji: bool,
    action: Option<Action>,
}

impl Look {
    fn new(font: Font, size: i32, color: Color) -> Self {
        Look { font, size, color, back: None, underline: false, strike: false, emoji: true, action: None }
    }

    fn link(size: i32, action: Action) -> Self {
        Look { underline: true, action: Some(action), ..Look::new(Font::Helvetica, size, theme::LINK) }
    }

    /// `hidden`: message with spoilers still concealed.
    fn span(s: &Span, size: i32, color: Color, bold: bool, hidden: Option<&str>) -> Self {
        let font = match (s.style.code, s.style.bold || bold, s.style.italic) {
            (true, ..) => Font::Courier,
            (_, true, true) => Font::HelveticaBoldItalic,
            (_, true, _) => Font::HelveticaBold,
            (_, _, true) => Font::HelveticaItalic,
            _ => Font::Helvetica,
        };
        let mut look = Look::new(font, size, color);
        if let Some(url) = &s.link {
            look = Look { font, ..Look::link(size, Action::OpenLink(url.clone())) };
        }
        look.underline |= s.style.underline;
        look.strike = s.style.strike;
        look.emoji = !s.style.code;
        if s.style.code || s.style.spoiler {
            look.back = Some(theme::HOVER);
        }
        if let Some(id) = hidden.filter(|_| s.style.spoiler) {
            let cover = Look::new(font, size, theme::MUTED);
            look = Look { back: Some(theme::MUTED), emoji: false, action: Some(Action::Reveal(id.into())), ..cover };
        }
        look
    }
}

enum Item {
    Text {
        x: i32,
        y: i32,
        s: String,
        look: Look,
    },
    /// Background of a code block or bar of a quote.
    Fill {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        r: i32,
        color: Color,
    },
    Emoji {
        x: i32,
        y: i32,
        index: usize,
    },
    /// Server emote or sticker.
    Asset {
        x: i32,
        y: i32,
        size: i32,
        url: String,
    },
    Avatar {
        y: i32,
        id: String,
        name: String,
    },
    Image {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        url: String,
        video: bool,
    },
    /// Connector, author and start of the message being replied to.
    Reply {
        y: i32,
        left: i32,
        w: i32,
        /// Author of that message; without pictures, none is shown.
        avatar: Option<String>,
        name: String,
        color: Color,
        text: String,
        italic: bool,
    },
    /// Line with the date, where a new day starts.
    Day {
        y: i32,
        w: i32,
        label: String,
    },
    /// Button that saves an attached file.
    File {
        x: i32,
        y: i32,
        w: i32,
        name: String,
        detail: String,
    },
    Pill {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        active: bool,
    },
}

impl Item {
    fn span(&self) -> (i32, i32) {
        match self {
            Item::Text { y, look, .. } => (*y, *y + LINE.max(look.size * 2)),
            Item::Emoji { y, .. } => (*y, *y + LINE),
            Item::Asset { y, size, .. } => (*y, *y + size),
            Item::Avatar { y, .. } => (*y, *y + AVATAR),
            Item::File { y, .. } => (*y, *y + FILE_H),
            Item::Day { y, .. } => (*y, *y + DAY),
            Item::Reply { y, .. } => (*y, *y + REPLY + 4),
            Item::Image { y, h, .. } | Item::Fill { y, h, .. } | Item::Pill { y, h, .. } => (*y, *y + *h),
        }
    }
}

struct Hit {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    action: Action,
}

#[derive(Default)]
struct Data {
    entries: Vec<Entry>,
    images: HashMap<String, ImageState>,
    items: Vec<Item>,
    hits: Vec<Hit>,
    ranges: Vec<(i32, i32, usize)>,
    height: i32,
    /// Distance scrolled from the end: 0 follows new messages.
    from_bottom: i32,
    /// Point of the scroll thumb held by the mouse.
    grab: Option<i32>,
    has_more: bool,
    loading: bool,
    wanted: Vec<String>,
    /// There is an animated image in view.
    moving: bool,
    /// Messages with spoilers revealed.
    revealed: HashSet<String>,
    /// Message just reached through a reply.
    flash: Option<String>,
}

#[derive(Clone)]
pub struct ChatView {
    pub widget: Widget,
    data: Rc<RefCell<Data>>,
    emit: Rc<dyn Fn(Action)>,
}

struct Pen {
    x: i32,
    y: i32,
    left: i32,
    right: i32,
    /// Line height.
    line: i32,
}

impl Pen {
    fn new(left: i32, y: i32, right: i32) -> Self {
        Pen { x: left, y, left, right, line: LINE }
    }

    fn newline(&mut self) {
        self.x = self.left;
        self.y += self.line;
    }
}

fn width_of(s: &str, font: Font, size: i32) -> i32 {
    draw::set_font(font, size);
    draw::width(s).ceil() as i32
}

fn put_text(data: &mut Data, pen: &mut Pen, s: &str, look: &Look) {
    let (x, y) = (pen.x, pen.y);
    let w = width_of(s, look.font, look.size);
    data.items.push(Item::Text { x, y, s: s.to_string(), look: look.clone() });
    if let Some(action) = &look.action {
        data.hits.push(Hit { x, y, w, h: pen.line, action: action.clone() });
    }
    pen.x += w;
}

/// Lays out a text in lines, handling words and emojis.
fn flow(data: &mut Data, pen: &mut Pen, text: &str, look: &Look) {
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            pen.newline();
        }
        flow_line(data, pen, line, look);
    }
}

/// An emote goes in the middle of the text as its id between private use characters,
/// which text formatting does not alter.
pub fn emote_mark(id: &str, animated: bool) -> String {
    format!("{}{id}\u{e002}", if animated { '\u{e001}' } else { '\u{e000}' })
}

/// Emote address at the start of `s` and bytes consumed.
fn emote_at(s: &str) -> Option<(String, usize)> {
    let animated = s.starts_with('\u{e001}');
    if !animated && !s.starts_with('\u{e000}') {
        return None;
    }
    let end = s.find('\u{e002}')?;
    Some((photos::emote_url(&s[3..end], animated), end + 3))
}

fn flow_line(data: &mut Data, pen: &mut Pen, line: &str, look: &Look) {
    let emoji_at = |s: &str| if look.emoji { emoji::match_at(s) } else { None };
    let mut rest = line;
    while !rest.is_empty() {
        if let Some((index, len)) = emoji_at(rest) {
            if pen.x + EMOJI > pen.right && pen.x > pen.left {
                pen.newline();
            }
            data.items.push(Item::Emoji { x: pen.x, y: pen.y + (pen.line - LINE) / 2, index });
            pen.x += EMOJI + 1;
            rest = &rest[len..];
            continue;
        }
        if let Some((url, len)) = emote_at(rest) {
            if pen.x + EMOJI > pen.right && pen.x > pen.left {
                pen.newline();
            }
            if look.emoji {
                data.items.push(Item::Asset { x: pen.x, y: pen.y + (pen.line - LINE) / 2 + 1, size: EMOJI, url });
                pen.x += EMOJI + 1;
            } else {
                // Covered by a spoiler.
                put_text(data, pen, "    ", look);
            }
            rest = &rest[len..];
            continue;
        }
        // A token ends after the spaces or before the next emoji.
        let mut end = rest.len();
        let mut seen_space = false;
        for (i, c) in rest.char_indices().skip(1) {
            if (seen_space && c != ' ') || (!c.is_ascii() && (emoji_at(&rest[i..]).is_some() || emote_at(&rest[i..]).is_some())) {
                end = i;
                break;
            }
            seen_space |= c == ' ';
        }
        if rest.starts_with(' ') {
            end = rest.len() - rest.trim_start_matches(' ').len();
        }
        let token = &rest[..end];
        rest = &rest[end..];

        let word_w = width_of(token.trim_end(), look.font, look.size);
        if pen.x + word_w > pen.right && pen.x > pen.left {
            pen.newline();
        }
        if pen.x + word_w <= pen.right {
            put_text(data, pen, token, look);
            continue;
        }
        // Word longer than the line: break by character.
        let mut chunk = String::new();
        let mut chunk_w = 0.0;
        draw::set_font(look.font, look.size);
        let mut buf = [0u8; 4];
        for c in token.chars() {
            let cw = draw::width(c.encode_utf8(&mut buf));
            if pen.x as f64 + chunk_w + cw > pen.right as f64 && !chunk.is_empty() {
                put_text(data, pen, &chunk, look);
                chunk.clear();
                pen.newline();
                chunk_w = 0.0;
            }
            chunk.push(c);
            chunk_w += cw;
        }
        if !chunk.is_empty() {
            put_text(data, pen, &chunk, look);
        }
    }
}

/// Lays out the formatted text of a message. Returns the position below it.
fn flow_markdown(data: &mut Data, e: &Entry, left: i32, right: i32, mut y: i32) -> i32 {
    let hidden = (!data.revealed.contains(&e.msg.id)).then_some(e.msg.id.as_str());
    for block in markdown::parse(&e.body) {
        match block {
            Block::Code(code) => {
                let at = data.items.len();
                let mut pen = Pen::new(left + 8, y + 7, right - 8);
                let look = Look { emoji: false, ..Look::new(Font::Courier, SIZE, theme::TEXT) };
                flow(data, &mut pen, &code, &look);
                let h = pen.y + LINE + 5 - (y + 2);
                let color = theme::PANEL;
                data.items.insert(at, Item::Fill { x: left, y: y + 2, w: right - left, h, r: 6, color });
                y += h + 5;
            }
            Block::Text { kind, quote, spans } => {
                let start = y;
                let mut x = if quote { left + 10 } else { left };
                let (size, color) = match kind {
                    Kind::Heading(level) => (20 - 2 * level as i32, theme::TEXT),
                    Kind::Small => (10, theme::MUTED),
                    _ => (SIZE, theme::TEXT),
                };
                let heading = matches!(kind, Kind::Heading(_));
                if let Kind::Item(depth, marker) = &kind {
                    let mut pen = Pen::new(x + 4 + *depth as i32 * 14, y, right);
                    put_text(data, &mut pen, marker, &Look::new(Font::Helvetica, SIZE, theme::MUTED));
                    x = pen.x + 6;
                }
                let mut pen = Pen::new(x, y, right);
                if heading {
                    pen.line = size + 8;
                }
                for s in &spans {
                    flow(data, &mut pen, &s.text, &Look::span(s, size, color, heading, hidden));
                }
                y = pen.y + pen.line;
                if quote {
                    let color = theme::THUMB;
                    data.items.push(Item::Fill { x: left, y: start, w: 3, h: y - start, r: 0, color });
                }
            }
        }
    }
    y
}

pub fn human_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    }
}

/// Size and type of a file, as shown under its name.
fn file_detail(a: &Attachment) -> String {
    let size = human_size(a.size);
    match a.filename.rsplit_once('.') {
        Some((_, kind)) if !kind.is_empty() && kind.len() <= 5 => format!("{size} · {}", kind.to_uppercase()),
        _ => size,
    }
}

fn thumb_size(a: &Attachment, avail: i32) -> (i32, i32) {
    let (w, h) = a.dimensions();
    let (w, h) = (w as f64, h as f64);
    let scale = (THUMB_W.min(avail) as f64 / w)
        .min(THUMB_H as f64 / h)
        .min(1.0);
    (((w * scale) as i32).max(16), ((h * scale) as i32).max(16))
}

/// Address of the full image, downscaled if it does not fit in `room` pixels.
pub fn preview_url(a: &Attachment, room: (i32, i32)) -> Option<String> {
    let (w, h) = a.dimensions();
    let (w, h) = (w as f64, h as f64);
    let fit = (room.0 as f64 / w).min(room.1 as f64 / h).min(1.0);
    let url = thumb_url(a, ((w * fit) as i32).max(1), ((h * fit) as i32).max(1))?;
    // Photos as PNG would be several times larger.
    let photo = a.content_type.as_deref() == Some("image/jpeg");
    Some(if photo { url.replace("&format=png", "&format=jpeg") } else { url })
}

/// Thumbnail URL: the media proxy already returns PNG at the right size, which
/// saves memory and covers formats FLTK cannot open (WebP).
fn thumb_url(a: &Attachment, w: i32, h: i32) -> Option<String> {
    let base = a.proxy_url.as_ref().or(a.url.as_ref())?;
    let sep = if base.contains('?') { '&' } else { '?' };
    // Only these formats may be animated.
    let format = match a.content_type.as_deref() {
        Some("image/gif" | "image/webp") => "webp&animated=true",
        _ => "png",
    };
    Some(format!("{base}{sep}width={w}&height={h}&format={format}"))
}

fn layout(data: &mut Data, width: i32) {
    data.items.clear();
    data.hits.clear();
    data.ranges.clear();
    data.wanted.clear();
    let right = (width - SIDE).max(120);
    let mut y = PAD;
    // Without pictures the messages take the avatar's space.
    let avatars = photos::enabled();
    let left = if avatars { SIDE + INDENT } else { SIDE };

    if data.has_more {
        let label = if data.loading {
            tr::loading()
        } else {
            tr::load_older()
        };
        put_text(data, &mut Pen::new(SIDE, y, right), label, &Look::link(SIZE, Action::LoadOlder));
        y += LINE + 4;
    }

    let entries = std::mem::take(&mut data.entries);
    for (i, e) in entries.iter().enumerate() {
        let new_day = i > 0 && entries[i - 1].day != e.day;
        if new_day {
            data.items.push(Item::Day { y, w: right - SIDE, label: e.day.clone() });
            y += DAY;
        }
        let top = y;
        let grouped = i > 0 && !new_day && e.quote.is_none() && !e.notice && {
            let p = &entries[i - 1];
            !p.notice
                && p.msg.author.id == e.msg.author.id
                && p.msg.timestamp.get(..15) == e.msg.timestamp.get(..15)
        };
        let mut head = top;
        if !grouped {
            y += if i > 0 { 5 } else { 0 };
            if let Some(q) = &e.quote {
                // Without pictures the connector needs its own room.
                let start = if avatars { left } else { left + 18 };
                let name_w = width_of(&q.author, Font::HelveticaBold, 11);
                let font = if q.media { Font::HelveticaItalic } else { Font::Helvetica };
                let picture = if avatars { MINI + 4 } else { 0 };
                let w = (picture + name_w + 6 + width_of(&q.text, font, 11)).min(right - start);
                data.items.push(Item::Reply {
                    y,
                    left: start,
                    w,
                    avatar: avatars.then(|| q.author_id.clone()),
                    name: q.author.clone(),
                    color: q.color.map_or(theme::MUTED, Color::from_hex),
                    text: q.text.clone(),
                    italic: q.media,
                });
                data.hits.push(Hit { x: start, y, w, h: REPLY, action: Action::Jump(q.id.clone()) });
                y += REPLY;
                head = y;
            }
            if avatars {
                data.items.push(Item::Avatar {
                    y: y + 2,
                    id: e.msg.author.id.clone(),
                    name: e.author.clone(),
                });
            }
            // A notice sentence continues on the author line, at avatar height.
            let mut pen = Pen::new(left, if e.notice && avatars { y + 4 } else { y }, right);
            let plain = if e.mine { theme::LINK } else { theme::TEXT };
            let ink = e.color.map_or(plain, Color::from_hex);
            put_text(data, &mut pen, &e.author, &Look::new(Font::HelveticaBold, SIZE, ink));
            if e.notice {
                let text = e.body.strip_prefix(&e.author).unwrap_or(&e.body);
                flow(data, &mut pen, text, &Look::new(Font::Helvetica, SIZE, theme::MUTED));
                y = pen.y;
            }
            pen.x += 8;
            put_text(data, &mut pen, &e.time, &Look::new(Font::Helvetica, 11, theme::MUTED));
            y += LINE;
        }
        if !e.notice {
            y = flow_markdown(data, e, left, right, y);
        }
        for a in e.msg.attachments() {
            if a.is_image() || a.is_video() {
                let (w, h) = thumb_size(a, right - left);
                if let Some(url) = thumb_url(a, w, h) {
                    if !data.images.contains_key(&url) {
                        data.images.insert(url.clone(), ImageState::Pending);
                        data.wanted.push(url.clone());
                    }
                    data.items.push(Item::Image { x: left, y: y + 2, w, h, url, video: a.is_video() });
                    data.hits.push(Hit { x: left, y: y + 2, w, h, action: Action::OpenMedia(a.clone()) });
                    y += h + 6;
                    continue;
                }
            }
            let (name, detail) = (a.filename.clone(), file_detail(a));
            let text = width_of(&name, Font::HelveticaBold, SIZE).max(width_of(&detail, Font::Helvetica, 11));
            let w = (text + 54).min(FILE_W).min(right - left);
            data.items.push(Item::File { x: left, y: y + 3, w, name, detail });
            data.hits.push(Hit { x: left, y: y + 3, w, h: FILE_H, action: Action::Download(a.clone()) });
            y += FILE_H + 6;
        }
        for s in e.msg.stickers.iter().flatten() {
            let url = photos::sticker_url(&s.id, s.animated);
            data.items.push(Item::Asset { x: left, y: y + 2, size: STICKER, url });
            y += STICKER + 6;
        }
        if !e.msg.reactions().is_empty() {
            let mut x = left;
            y += 2;
            for r in e.msg.reactions() {
                let known = r.emoji.id.is_none().then(|| emoji::match_at(&r.emoji.name)).flatten();
                let image = known.is_some() || r.emoji.id.is_some();
                let label = if image { r.count.to_string() } else { format!("{} {}", r.emoji.name, r.count) };
                let icon = if image { EMOJI + 3 } else { 0 };
                let w = icon + width_of(&label, Font::Helvetica, 12) + 12;
                if x + w > right && x > left {
                    x = left;
                    y += 22;
                }
                let mine = r.me == Some(true);
                data.items.push(Item::Pill { x, y, w, h: 20, active: mine });
                if let Some((index, _)) = known {
                    data.items.push(Item::Emoji { x: x + 5, y: y + 1, index });
                } else if let Some(id) = &r.emoji.id {
                    let url = photos::emote_url(id, false);
                    data.items.push(Item::Asset { x: x + 5, y: y + 2, size: EMOJI, url });
                }
                data.items.push(Item::Text {
                    x: x + 6 + icon,
                    y: y + 1,
                    s: label,
                    look: Look::new(Font::Helvetica, SIZE, theme::TEXT),
                });
                data.hits.push(Hit {
                    x,
                    y,
                    w,
                    h: 20,
                    action: Action::ToggleReaction(e.msg.id.clone(), r.emoji.clone(), !mine),
                });
                x += w + 4;
            }
            y += 24;
        }
        y += 2;
        // The avatar is taller than a one-line message.
        if !grouped && avatars {
            y = y.max(head + AVATAR + 4);
        }
        data.ranges.push((top, y, i));
    }
    data.entries = entries;
    data.height = y + PAD;
}

impl ChatView {
    pub fn new(widget: Widget, emit: impl Fn(Action) + 'static) -> Self {
        let data = Rc::new(RefCell::new(Data {
            loading: true,
            has_more: true,
            ..Data::default()
        }));
        let mut view = ChatView {
            widget,
            data,
            emit: Rc::new(emit),
        };

        let data = view.data.clone();
        view.widget.draw(move |w| {
            paint(&mut data.borrow_mut(), w.x(), w.y(), w.w(), w.h());
        });

        let mut v = view.clone();
        view.widget.resize_callback(move |_, _, _, _, _| v.relayout());

        let mut v = view.clone();
        view.widget.handle(move |w, ev| match ev {
            Event::MouseWheel => {
                let step = match app::event_dy() {
                    MouseWheel::Up => 54,
                    MouseWheel::Down => -54,
                    _ => 0,
                };
                v.scroll_by(step);
                true
            }
            Event::Enter => true,
            Event::Move => {
                let over = v.hit(app::event_x() - w.x(), app::event_y() - w.y()).is_some();
                if let Some(mut win) = w.window() {
                    win.set_cursor(if over { Cursor::Hand } else { Cursor::Default });
                }
                true
            }
            Event::Leave => {
                if let Some(mut win) = w.window() {
                    win.set_cursor(Cursor::Default);
                }
                true
            }
            Event::Push => {
                let (x, y) = (app::event_x() - w.x(), app::event_y() - w.y());
                let scroll = v.scroll();
                if x >= w.w() - Scroll::WIDTH && scroll.max() > 0 {
                    let mut d = v.data.borrow_mut();
                    d.grab = Some(scroll.grab(Self::offset(&d, w.h()), y));
                    return true;
                }
                let action = if app::event_mouse_button() == app::MouseButton::Right {
                    v.message_at(y).map(Action::Menu)
                } else {
                    v.hit(x, y)
                };
                // No borrow may be active: the action may open menus.
                if let Some(a) = action {
                    (v.emit)(a);
                }
                true
            }
            Event::Drag => {
                let grab = v.data.borrow().grab;
                if let Some(grab) = grab {
                    let scroll = v.scroll();
                    let offset = scroll.offset(app::event_y() - w.y() - grab);
                    v.data.borrow_mut().from_bottom = scroll.max() - offset;
                    v.widget.redraw();
                }
                true
            }
            Event::Released => {
                v.data.borrow_mut().grab = None;
                true
            }
            _ => false,
        });
        view
    }

    fn scroll(&self) -> Scroll {
        Scroll {
            view: self.widget.h(),
            content: self.data.borrow().height,
        }
    }

    fn offset(d: &Data, view_h: i32) -> i32 {
        let max = (d.height - view_h).max(0);
        max - d.from_bottom.clamp(0, max)
    }

    fn hit(&self, x: i32, y: i32) -> Option<Action> {
        let d = self.data.borrow();
        let y = y + Self::offset(&d, self.widget.h());
        d.hits
            .iter()
            .find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h)
            .map(|h| h.action.clone())
    }

    fn message_at(&self, y: i32) -> Option<String> {
        let d = self.data.borrow();
        let y = y + Self::offset(&d, self.widget.h());
        d.ranges
            .iter()
            .find(|(a, b, _)| y >= *a && y < *b)
            .map(|&(_, _, i)| d.entries[i].msg.id.clone())
    }

    fn scroll_by(&mut self, up: i32) {
        let max = self.scroll().max();
        let at_top = {
            let mut d = self.data.borrow_mut();
            d.from_bottom = (d.from_bottom + up).clamp(0, max);
            up > 0 && d.from_bottom == max && d.has_more && !d.loading
        };
        self.widget.redraw();
        if at_top {
            (self.emit)(Action::LoadOlder);
        }
    }

    pub fn relayout(&mut self) {
        let wanted = {
            let mut d = self.data.borrow_mut();
            layout(&mut d, self.widget.w());
            std::mem::take(&mut d.wanted)
        };
        self.widget.redraw();
        for url in wanted {
            (self.emit)(Action::NeedImage(url));
        }
    }

    /// Changes the messages while preserving the reading position.
    fn change(&mut self, keep_position: bool, f: impl FnOnce(&mut Data)) {
        let (before, scrolled) = {
            let d = self.data.borrow();
            (d.height, d.from_bottom > 0)
        };
        f(&mut self.data.borrow_mut());
        self.relayout();
        if keep_position && scrolled {
            let mut d = self.data.borrow_mut();
            d.from_bottom += (d.height - before).max(0);
        }
    }

    pub fn set_history(&mut self, entries: Vec<Entry>, has_more: bool) {
        self.change(false, |d| {
            d.entries = entries;
            d.has_more = has_more;
            d.loading = false;
            d.from_bottom = 0;
        });
    }

    pub fn prepend(&mut self, mut entries: Vec<Entry>, has_more: bool) {
        // The distance to the end does not change when adding at the top.
        self.change(false, |d| {
            entries.append(&mut d.entries);
            d.entries = entries;
            d.has_more = has_more;
            d.loading = false;
        });
    }

    pub fn push(&mut self, entry: Entry) {
        if self.data.borrow().entries.iter().any(|e| e.msg.id == entry.msg.id) {
            return;
        }
        let mine = entry.mine;
        self.change(!mine, |d| {
            d.entries.push(entry);
            if mine {
                d.from_bottom = 0;
            }
        });
    }

    pub fn set_loading(&mut self, loading: bool) {
        self.change(false, |d| d.loading = loading);
    }

    pub fn is_loading(&self) -> bool {
        self.data.borrow().loading
    }

    pub fn update(&mut self, id: &str, f: impl FnOnce(&mut Entry)) {
        let id = id.to_string();
        self.change(false, |d| {
            if let Some(e) = d.entries.iter_mut().find(|e| e.msg.id == id) {
                f(e);
            }
        });
    }

    /// Scrolls to a message and highlights it for a moment. Returns `false` if it
    /// is not loaded.
    pub fn jump(&mut self, id: &str) -> bool {
        let view = self.widget.h();
        {
            let mut d = self.data.borrow_mut();
            let range = d.ranges.iter().find(|&&(_, _, i)| d.entries[i].msg.id == id);
            let Some(&(top, ..)) = range else { return false };
            let max = (d.height - view).max(0);
            // A third of the way down, to show what came before it.
            d.from_bottom = max - (top - view / 3).clamp(0, max);
            d.flash = Some(id.to_string());
        }
        self.widget.redraw();
        let (data, mut widget, id) = (self.data.clone(), self.widget.clone(), id.to_string());
        app::add_timeout3(FLASH, move |_| {
            let mut d = data.borrow_mut();
            if d.flash.as_ref() == Some(&id) {
                d.flash = None;
                if !widget.was_deleted() {
                    widget.redraw();
                }
            }
        });
        true
    }

    pub fn has_more(&self) -> bool {
        self.data.borrow().has_more
    }

    /// Updates the name colors, laying out again only if any changed.
    pub fn recolor(&mut self, color: impl Fn(&str) -> Option<u32>) {
        let mut changed = false;
        for e in &mut self.data.borrow_mut().entries {
            let new = color(&e.msg.author.id);
            changed |= e.color != new;
            e.color = new;
            if let Some(q) = &mut e.quote {
                let new = color(&q.author_id);
                changed |= q.color != new;
                q.color = new;
            }
        }
        if changed {
            self.relayout();
        }
    }

    pub fn reveal(&mut self, id: String) {
        self.change(false, |d| {
            d.revealed.insert(id);
        });
    }

    pub fn remove(&mut self, id: &str) {
        self.change(false, |d| d.entries.retain(|e| e.msg.id != id));
    }

    pub fn oldest_id(&self) -> Option<String> {
        self.data.borrow().entries.first().map(|e| e.msg.id.clone())
    }

    pub fn newest_id(&self) -> Option<String> {
        self.data.borrow().entries.last().map(|e| e.msg.id.clone())
    }

    /// Author and content of a message, and whether it is the user's own.
    pub fn describe(&self, id: &str) -> Option<(String, Message, bool)> {
        let d = self.data.borrow();
        d.entries
            .iter()
            .find(|e| e.msg.id == id)
            .map(|e| (e.author.clone(), e.msg.clone(), e.mine))
    }

    /// For marking as unread from a message: the one before it, if loaded, and how
    /// many from other people start there.
    pub fn unread_from(&self, id: &str) -> (Option<String>, u32) {
        let d = self.data.borrow();
        let Some(at) = d.entries.iter().position(|e| e.msg.id == id) else { return (None, 0) };
        let previous = at.checked_sub(1).map(|i| d.entries[i].msg.id.clone());
        (previous, d.entries[at..].iter().filter(|e| !e.mine).count() as u32)
    }

    /// Redraws if there are animated images in view.
    pub fn animate(&mut self) {
        if self.data.borrow().moving {
            self.widget.redraw();
        }
    }

    pub fn set_image(&mut self, url: &str, bytes: Option<&[u8]>) {
        {
            let mut d = self.data.borrow_mut();
            let Some(slot) = d.images.get_mut(url) else {
                return;
            };
            *slot = match bytes.and_then(Picture::new) {
                Some(img) => ImageState::Ready(img),
                None => ImageState::Failed,
            };
        }
        self.widget.redraw();
    }
}

pub fn decode(bytes: &[u8]) -> Option<RgbImage> {
    use fltk::image::{JpegImage, PngImage};
    if bytes.starts_with(b"\x89PNG") {
        PngImage::from_data(bytes).ok()?.to_rgb().ok()
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        JpegImage::from_data(bytes).ok()?.to_rgb().ok()
    } else {
        None
    }
}

fn paint(d: &mut Data, x: i32, y: i32, w: i32, h: i32) {
    d.moving = false;
    draw::push_clip(x, y, w, h);
    draw::draw_rect_fill(x, y, w, h, theme::BG);
    let offset = ChatView::offset(d, h);
    if d.entries.is_empty() {
        draw::set_font(Font::Helvetica, 12);
        draw::set_draw_color(theme::MUTED);
        let text = if d.loading { tr::loading() } else { tr::no_messages() };
        draw::draw_text(text, x + SIDE, y + h - PAD);
    }
    let flash = d.ranges.iter().find(|&&(_, _, i)| d.flash.as_ref() == Some(&d.entries[i].msg.id));
    if let Some(&(top, bottom, _)) = flash {
        draw::draw_rect_fill(x, y + top - offset, w, bottom - top, theme::SOFT);
    }
    for item in &d.items {
        let (top, bottom) = item.span();
        if bottom < offset || top > offset + h {
            continue;
        }
        match item {
            Item::Text { x: ix, y: iy, s, look } => {
                draw::set_font(look.font, look.size);
                let (tx, ty) = (x + ix, y + iy - offset);
                let width = draw::width(s).ceil() as i32;
                let base = ty + look.size.max(SIZE) + 1;
                if let Some(back) = look.back {
                    draw::draw_rect_fill(tx, ty + 1, width, look.size + 4, back);
                }
                draw::set_draw_color(look.color);
                draw::draw_text(s, tx, base);
                if look.underline {
                    draw::draw_line(tx, base + 2, tx + width, base + 2);
                }
                if look.strike {
                    draw::draw_line(tx, base - look.size / 3, tx + width, base - look.size / 3);
                }
            }
            Item::Fill { x: ix, y: iy, w: iw, h: ih, r, color } => {
                theme::rounded(x + ix, y + iy - offset, *iw, *ih, *r, *color);
            }
            Item::Emoji { x: ix, y: iy, index } => {
                if let Some(mut img) = emoji::image(*index, EMOJI) {
                    img.draw(x + ix, y + iy - offset + 1, EMOJI, EMOJI);
                }
            }
            Item::Asset { x: ix, y: iy, size, url } => {
                d.moving |= photos::draw_asset(url, x + ix, y + iy - offset, *size);
            }
            Item::Avatar { y: iy, id, name } => widgets::avatar(x + SIDE, y + iy - offset, AVATAR, id, name),
            Item::Reply { y: iy, left, w: iw, avatar, name, color, text, italic } => {
                let (mut tx, ty) = (x + left, y + iy - offset);
                // From the top of the author's picture, up and into the quoted line.
                let from = if avatar.is_some() { x + SIDE + AVATAR / 2 } else { x + SIDE + 3 };
                let mid = ty + REPLY / 2 - 1;
                draw::set_draw_color(theme::THUMB);
                draw::set_line_style(draw::LineStyle::Solid, 2);
                draw::draw_line(from, ty + REPLY + 1, from, mid + 5);
                draw::draw_arc(from, mid, 11, 11, 90.0, 180.0);
                draw::draw_line(from + 5, mid, tx - 4, mid);
                draw::set_line_style(draw::LineStyle::Solid, 0);
                let end = tx + iw;
                if let Some(id) = avatar {
                    widgets::avatar(tx, ty + 2, MINI, id, name);
                    tx += MINI + 4;
                }
                draw::set_font(Font::HelveticaBold, 11);
                draw::set_draw_color(*color);
                let name_w = (draw::width(name).ceil() as i32).min(end - tx);
                widgets::clipped_text(name, tx, ty + 1, name_w, 16);
                tx += name_w + 6;
                draw::set_font(if *italic { Font::HelveticaItalic } else { Font::Helvetica }, 11);
                draw::set_draw_color(theme::MUTED);
                if end - tx > 12 {
                    widgets::clipped_text(text, tx, ty + 1, end - tx, 16);
                }
            }
            Item::Day { y: iy, w: iw, label } => {
                let cy = y + iy - offset + DAY / 2;
                draw::set_font(Font::HelveticaBold, 11);
                let text = draw::width(label).ceil() as i32;
                draw::draw_rect_fill(x + SIDE, cy, *iw, 1, theme::BORDER);
                // The date interrupts the line in the middle.
                let at = x + SIDE + (iw - text) / 2;
                draw::draw_rect_fill(at - 8, cy - 8, text + 16, 17, theme::BG);
                draw::set_draw_color(theme::MUTED);
                draw::draw_text2(label, at, cy - 8, text, 16, Align::Center);
            }
            Item::Image { x: ix, y: iy, w: iw, h: ih, url, video } => {
                let (tx, ty) = (x + ix, y + iy - offset);
                match d.images.get_mut(url) {
                    Some(ImageState::Ready(picture)) => {
                        d.moving |= picture.moving();
                        let img = picture.frame();
                        if img.data_w() != *iw || img.data_h() != *ih || img.depth() != ColorDepth::Rgb8 {
                            img.scale(*iw, *ih, true, true);
                        }
                        img.draw(tx, ty, *iw, *ih);
                    }
                    state => {
                        draw::draw_rect_fill(tx, ty, *iw, *ih, theme::PANEL);
                        draw::set_font(Font::Helvetica, 11);
                        draw::set_draw_color(theme::MUTED);
                        let note = if matches!(state, Some(ImageState::Failed)) {
                            tr::image_unavailable()
                        } else {
                            tr::image_loading()
                        };
                        if !video {
                            draw::draw_text(note, tx + 4, ty + 14);
                        }
                    }
                }
                if *video {
                    let (cx, cy) = (tx + iw / 2, ty + ih / 2);
                    draw::draw_circle_fill(cx - 22, cy - 22, 44, theme::ACCENT);
                    Icon::Play.draw(cx + 1, cy, Color::White);
                }
            }
            Item::File { x: ix, y: iy, w: iw, name, detail } => {
                let (tx, ty) = (x + ix, y + iy - offset);
                theme::rounded(tx, ty, *iw, FILE_H, 8, theme::BORDER);
                theme::rounded(tx + 1, ty + 1, *iw - 2, FILE_H - 2, 7, theme::PANEL);
                theme::rounded(tx + 7, ty + 7, 30, 30, 6, theme::ACCENT);
                Icon::Download.draw(tx + 22, ty + 22, Color::White);
                draw::set_font(Font::HelveticaBold, SIZE);
                draw::set_draw_color(theme::TEXT);
                widgets::clipped_text(name, tx + 45, ty + 6, iw - 53, 17);
                draw::set_font(Font::Helvetica, 11);
                draw::set_draw_color(theme::MUTED);
                widgets::clipped_text(detail, tx + 45, ty + 23, iw - 53, 15);
            }
            Item::Pill { x: ix, y: iy, w: iw, h: ih, active } => {
                let (tx, ty) = (x + ix, y + iy - offset);
                theme::rounded(tx, ty, *iw, *ih, 9, if *active { theme::ACCENT } else { theme::BORDER });
                let fill = if *active { theme::SOFT } else { theme::PANEL };
                theme::rounded(tx + 1, ty + 1, *iw - 2, *ih - 2, 8, fill);
            }
        }
    }
    Scroll { view: h, content: d.height }.paint(x + w, y, offset);
    draw::pop_clip();
}
