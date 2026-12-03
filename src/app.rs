//! Client state and message handling. Runs entirely on the UI thread;
//! anything blocking goes to its own thread through `spawn`.

use crate::i18n as tr;
use crate::api::{self, Api, ApiError, LoginResult};
use crate::config::Config;
use crate::model::{self, *};
use crate::ui::chat::{ChatCmd, ChatWindow};
use crate::ui::chatview::{self, Action, Entry, Quote};
use crate::ui::login::LoginWindow;
use crate::ui::roster::{Line, Roster, Row, Tab, status_label, STATUSES};
use crate::ui::picker::Pick;
use crate::ui::dialogs::{self, alert, confirm};
use crate::ui::frame::Show;
use crate::ui::menu::{self, Item, Mark};
use crate::ui::widgets::Icon;
use crate::ui::viewer::Viewer;
use crate::ui::{photos, suggest, theme, Download, Msg};
use crate::taskbar::Badges;
use crate::tray::{self, Tray};
use crate::{gateway, images, markdown, win};
use fltk::app::Sender;
use fltk::prelude::*;
use fltk::{group::Flex, window::DoubleWindow};
use fltk::{app, dialog};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const TYPING_TTL: Duration = Duration::from_secs(10);

pub struct State {
    tx: Sender<Msg>,
    cfg: Config,
    api: Option<Arc<Api>>,
    gateway: Option<std::sync::mpsc::Sender<Value>>,
    /// Invalidates events from closed connections.
    generation: u64,
    pub images: images::Loader,

    me: User,
    users: HashMap<String, User>,
    presence: HashMap<String, String>,
    channels: HashMap<String, Channel>,
    /// People in the main server and the roles of each one.
    members: HashMap<String, Vec<String>>,
    /// Roles of the main server.
    roles: HashMap<String, Role>,
    /// Emotes and stickers of each server.
    emotes: BTreeMap<String, Vec<Asset>>,
    stickers: BTreeMap<String, Vec<Asset>>,
    relationships: HashMap<String, i64>,
    read: HashMap<String, u64>,
    /// When the user joined each server: anything older is not news.
    joined: HashMap<String, u64>,
    unread: HashMap<String, u32>,
    typing: HashMap<String, HashMap<String, Instant>>,
    guild: Option<String>,
    guild_names: HashMap<String, String>,
    /// Address of the main server's logo.
    logo: Option<String>,
    status: usize,
    collapsed: HashSet<String>,

    login: Option<LoginWindow>,
    pending: Option<(api::Instance, String)>,
    roster: Option<Roster>,
    roster_dirty: bool,
    /// Conversations marked as unread by hand: not read again until reopened.
    held: HashSet<String>,
    /// Replied messages still being looked for in older history: per conversation,
    /// the message and how many more pages to load.
    seeking: HashMap<String, (String, u8)>,
    chats: HashMap<String, ChatWindow>,
    /// Text typed but not sent in closed conversations.
    drafts: HashMap<String, String>,
    viewer: Option<Viewer>,
    tray: Tray,
    badges: Badges,
    /// Started with Windows: opens only the icon near the clock.
    start_hidden: bool,
    pub quit: bool,
}

/// Runs a network call off the UI thread.
fn spawn(tx: Sender<Msg>, f: impl FnOnce(&Sender<Msg>) -> Option<Msg> + Send + 'static) {
    std::thread::spawn(move || {
        if let Some(m) = f(&tx) {
            tx.send(m);
        }
    });
}

fn alert_on_error<T>(r: Result<T, ApiError>) -> Option<Msg> {
    r.err().map(|e| Msg::Alert(e.to_string()))
}

fn safe_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim_matches(['.', ' ']);
    if cleaned.is_empty() {
        tr::file().into()
    } else {
        cleaned.into()
    }
}

/// Replaces each `:name:` with whatever `find` returns for the name.
fn replace_emotes(text: &str, find: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(':') {
        let (before, after) = (&rest[..start], &rest[start + 1..]);
        out.push_str(before);
        // It may already be in its final form, `<:name:id>`.
        let done = before.ends_with('<') || before.ends_with("<a");
        let found = after.find(':').filter(|_| !done).and_then(|end| Some((find(&after[..end])?, end)));
        match found {
            Some((emote, end)) => {
                out.push_str(&emote);
                rest = &after[end + 1..];
            }
            None => {
                out.push(':');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

impl State {
    pub fn new(tx: Sender<Msg>) -> Self {
        let cfg = Config::load();
        crate::i18n::init(&cfg.language);
        theme::apply(cfg.dark);
        photos::enable(cfg.photos);
        State {
            tx,
            cfg,
            api: None,
            gateway: None,
            generation: 0,
            images: images::Loader::new(tx),
            me: User::default(),
            users: HashMap::new(),
            presence: HashMap::new(),
            channels: HashMap::new(),
            members: HashMap::new(),
            roles: HashMap::new(),
            emotes: BTreeMap::new(),
            stickers: BTreeMap::new(),
            relationships: HashMap::new(),
            read: HashMap::new(),
            joined: HashMap::new(),
            unread: HashMap::new(),
            typing: HashMap::new(),
            guild: None,
            guild_names: HashMap::new(),
            logo: None,
            status: 0,
            collapsed: HashSet::new(),
            login: None,
            pending: None,
            roster: None,
            roster_dirty: false,
            held: HashSet::new(),
            seeking: HashMap::new(),
            chats: HashMap::new(),
            drafts: HashMap::new(),
            viewer: None,
            tray: Tray::new(tx),
            badges: Badges::default(),
            start_hidden: std::env::args().any(|a| a == win::HIDDEN_ARG),
            quit: false,
        }
    }

    pub fn start(&mut self) {
        self.start_hidden &= self.cfg.token.is_some();
        self.show_login();
        if self.cfg.token.is_some() {
            if let Some(l) = &mut self.login {
                l.busy(true, tr::connecting());
            }
            self.resume(Duration::ZERO);
        }
    }

    /// Signs in again with the saved token, after a delay.
    fn resume(&mut self, wait: Duration) {
        let Some(token) = self.cfg.token.as_deref().and_then(win::unprotect) else {
            if let Some(l) = &mut self.login {
                l.busy(false, tr::sign_in_again());
            }
            return;
        };
        let server = self.cfg.server.clone();
        spawn(self.tx, move |_| {
            std::thread::sleep(wait);
            Some(Msg::Connect(
                api::discover(&server)
                    .map(|i| Api::new(i, token))
                    .map_err(|e| e.to_string()),
            ))
        });
    }

    fn show(&self) -> Show {
        if self.start_hidden {
            Show::Hidden
        } else {
            Show::Active
        }
    }

    fn apply_theme(&self) {
        theme::apply(self.cfg.dark);
        for win in self.roster.iter().map(|r| &r.win).chain(self.chats.values().map(|c| &c.win)) {
            theme::title_bar(win);
        }
    }

    fn settings(&mut self) {
        let mut autostart = win::autostart();
        let before = autostart;
        let language = tr::resolve(&self.cfg.language);
        if !dialogs::settings(&mut self.cfg, &mut autostart) {
            return;
        }
        self.cfg.save();
        if autostart != before {
            win::set_autostart(autostart);
        }
        photos::enable(self.cfg.photos);
        self.chats.values_mut().for_each(|c| c.view.relayout());
        self.apply_theme();
        let chosen = tr::resolve(&self.cfg.language);
        if chosen != language {
            alert(tr::restart_notice(chosen));
        }
    }

    /// Brings the main window to the front; if hidden, back to the corner.
    fn show_main(&mut self) {
        if let Some(r) = &mut self.roster {
            if win::is_hidden(r.win.raw_handle() as _) {
                r.to_corner();
            }
        }
        let main = self.roster.as_ref().map(|r| &r.win).or(self.login.as_ref().map(|l| &l.win));
        if let Some(w) = main {
            win::restore(w.raw_handle() as _);
            self.badges.forget(w.raw_handle() as _);
        }
    }

    fn show_login(&mut self) {
        if self.login.is_none() {
            self.login = Some(LoginWindow::new(&self.cfg, self.show(), self.tx));
        }
    }

    pub fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::LoginSubmit => self.submit_login(),
            Msg::LoginDone(result) => self.login_done(result),
            // The user signed in or out on their own during the wait.
            Msg::Connect(_) if self.api.is_some() || self.cfg.token.is_none() => {}
            Msg::Connect(Ok(api)) => self.connect(api),
            Msg::Connect(Err(e)) => {
                if let Some(l) = &mut self.login {
                    l.busy(false, &tr::retry_later(&e));
                }
                self.resume(Duration::from_secs(15));
            }
            Msg::Gateway(generation, event) => {
                if generation == self.generation {
                    self.gateway_event(event);
                }
            }
            Msg::Profile => self.profile_menu(),
            Msg::ToggleTheme => {
                self.cfg.dark = !self.cfg.dark;
                self.cfg.save();
                self.apply_theme();
            }
            Msg::Settings => self.settings(),
            Msg::NewGroup => self.new_group(),
            Msg::CloseMain if !self.cfg.close_hides => self.quit = true,
            Msg::CloseMain => {
                if let Some(r) = &self.roster {
                    win::hide(r.win.raw_handle() as _);
                }
            }
            Msg::ShowMain => self.show_main(),
            Msg::Quit => self.quit = true,
            Msg::RosterChanged => self.roster_dirty = true,
            Msg::RosterOpen(Row::Section(key)) => {
                if !self.collapsed.remove(&key) {
                    self.collapsed.insert(key);
                }
                self.roster_dirty = true;
            }
            Msg::RosterOpen(Row::Text(id) | Row::Group(id)) => self.open_chat(&id),
            Msg::RosterOpen(Row::User(id)) => self.open_user(id),
            Msg::RosterMenu(row) => self.roster_menu(row),
            Msg::Chat(channel, cmd) => self.chat_command(channel, cmd),
            Msg::History { channel, older, result } => self.history(&channel, older, result),
            Msg::OpenChannel(result) => {
                if let Some(r) = &mut self.roster {
                    r.set_notice("");
                }
                match result {
                    Ok(v) => {
                        if let Some(id) = self.upsert_channel(&v) {
                            self.open_chat(&id);
                        }
                    }
                    Err(e) => alert(&e),
                }
            }
            Msg::Image(url, data) => {
                if self.logo.as_ref() == Some(&url) {
                    let size = tray::balloon_size() as usize;
                    let logo = data.as_deref().and_then(chatview::decode);
                    match logo.and_then(|i| photos::cut(&i, size, size as f32 / 5.0)) {
                        Some(pixels) => self.tray.set_logo(Some(pixels)),
                        // Tries again on the next connection.
                        None => self.logo = None,
                    }
                    return;
                }
                if photos::loaded(&url, data.as_deref()) {
                    return;
                }
                if let Some(v) = self.viewer.as_mut().filter(|v| v.source == url) {
                    v.set_image(data.as_deref());
                }
                for chat in self.chats.values_mut() {
                    chat.view.set_image(&url, data.as_deref());
                }
            }
            Msg::Animate => {
                self.chats.values_mut().for_each(|c| c.view.animate());
                if let Some(v) = &mut self.viewer {
                    v.animate();
                }
            }
            Msg::CloseViewer => self.close_viewer(),
            Msg::Video(file, state) => {
                let viewer = self.viewer.as_mut().filter(|v| v.source == file);
                match (viewer.and_then(|v| v.video.as_mut()), state) {
                    (Some(v), Download::Progress(percent)) => v.say(&tr::video_progress(percent)),
                    (Some(v), Download::Done) => v.play(file.as_ref()),
                    (Some(v), Download::Failed(e)) => v.say(&e),
                    // The window was closed during the download.
                    (None, Download::Done) => {
                        let _ = std::fs::remove_file(file);
                    }
                    (None, _) => {}
                }
            }
            Msg::Activity(channel, text) => {
                if let Some(c) = self.chats.get_mut(&channel) {
                    c.activity = text;
                }
                self.chat_status(&channel);
            }
            Msg::SendFailed { channel, text, error } => {
                if let Some(c) = self.chats.get_mut(&channel) {
                    if c.input.value().is_empty() {
                        c.input.set_value(&text);
                    }
                    c.activity.clear();
                } else {
                    self.drafts.entry(channel.clone()).or_insert(text);
                }
                self.chat_status(&channel);
                alert(&tr::send_failed(error));
            }
            Msg::EditFailed { channel, message, text, error } => {
                if let Some(c) = self.chats.get_mut(&channel).filter(|c| c.editing.is_none()) {
                    c.edit(message, &text);
                    self.chat_status(&channel);
                }
                alert(&tr::send_failed(error));
            }
            Msg::Alert(e) => alert(&e),
            Msg::Tick => self.tick(),
        }
    }

    /// Called after draining the queue, so the list is redrawn only once.
    pub fn flush(&mut self) {
        if self.quit {
            self.remember_size();
        }
        if std::mem::take(&mut self.roster_dirty) {
            self.fill_roster();
            self.recolor_chats();
        }
    }

    // ---------------------------------------------------------------- session

    fn submit_login(&mut self) {
        let Some(login) = &mut self.login else { return };
        let form = login.form();
        if let Some((instance, ticket)) = self.pending.clone() {
            if form.code.is_empty() {
                return;
            }
            login.busy(true, tr::checking_code());
            spawn(self.tx, move |_| {
                let anon = Api::new(instance.clone(), String::new());
                Some(Msg::LoginDone(
                    anon.login_totp(&ticket, &form.code)
                        .map(|t| (instance, LoginResult::Token(t)))
                        .map_err(|e| e.to_string()),
                ))
            });
            return;
        }
        if form.server.trim().is_empty() {
            login.busy(false, tr::enter_server());
            return;
        }
        if form.user.is_empty() || form.password.is_empty() {
            login.busy(false, tr::enter_credentials());
            return;
        }
        login.busy(true, tr::signing_in());
        self.cfg.server = form.server.clone();
        self.cfg.username = form.user.clone();
        spawn(self.tx, move |_| {
            Some(Msg::LoginDone(
                api::discover(&form.server)
                    .and_then(|instance| {
                        let anon = Api::new(instance.clone(), String::new());
                        anon.login(&form.user, &form.password).map(|r| (instance, r))
                    })
                    .map_err(|e| e.to_string()),
            ))
        });
    }

    fn login_done(&mut self, result: Result<(api::Instance, LoginResult), String>) {
        let Some(login) = &mut self.login else { return };
        match result {
            Ok((instance, LoginResult::Totp(ticket))) => {
                self.pending = Some((instance, ticket));
                login.ask_code();
                login.busy(false, tr::enter_code());
            }
            Ok((instance, LoginResult::Token(token))) => {
                self.pending = None;
                self.cfg.token = if login.form().remember {
                    win::protect(&token)
                } else {
                    None
                };
                self.cfg.save();
                self.connect(Api::new(instance, token));
            }
            Err(e) => login.busy(false, &e),
        }
    }

    fn connect(&mut self, api: Arc<Api>) {
        if let Some(l) = &mut self.login {
            l.busy(true, tr::connecting());
        }
        self.generation += 1;
        let generation = self.generation;
        let tx = self.tx;
        self.images.set_api(api.clone());
        photos::connect(self.images.clone(), &api.instance.media);
        self.gateway = Some(gateway::spawn(
            api.instance.gateway.clone(),
            api.token.clone(),
            move |e| tx.send(Msg::Gateway(generation, e)),
        ));
        self.api = Some(api);
    }

    fn disconnect(&mut self, reason: &str) {
        self.generation += 1;
        self.gateway = None;
        self.api = None;
        self.cfg.token = None;
        self.cfg.save();
        self.start_hidden = false;
        for id in self.chats.keys().cloned().collect::<Vec<_>>() {
            self.close_chat(&id);
        }
        self.drafts.clear();
        self.close_viewer();
        self.remember_size();
        if let Some(r) = self.roster.take() {
            DoubleWindow::delete(r.win);
        }
        if let Some(l) = self.login.take() {
            DoubleWindow::delete(l.win);
        }
        self.channels.clear();
        self.users.clear();
        self.presence.clear();
        self.members.clear();
        self.roles.clear();
        self.unread.clear();
        self.guild_names.clear();
        self.set_logo(None);
        self.tray.update("Fluxer Lite", 0);
        self.show_login();
        if let Some(l) = &mut self.login {
            l.busy(false, reason);
        }
    }

    fn set_status(&mut self, index: usize) {
        self.status = index;
        self.command(json!({ "op": 3, "d": { "status": STATUSES[index], "afk": false } }));
        if let Some(r) = &mut self.roster {
            r.set_status(index);
        }
    }

    fn profile_menu(&mut self) {
        let dots = [theme::ONLINE, theme::IDLE, theme::DND, theme::OFFLINE];
        let mut items: Vec<Item> = (0..STATUSES.len())
            .map(|i| Item::marked(status_label(i), Mark::Dot(dots[i])).checked(i == self.status))
            .collect();
        items.push(Item::new(tr::sign_out(), Icon::Exit).danger().separated());
        match menu::popup(&items) {
            Some(i) if i < STATUSES.len() => self.set_status(i),
            Some(_) if confirm(tr::confirm_sign_out(), tr::leave()) => {
                if let Some(api) = self.api.clone() {
                    spawn(self.tx, move |_| {
                        let _ = api.logout();
                        None
                    });
                }
                self.disconnect("");
            }
            _ => {}
        }
    }

    fn command(&self, v: Value) {
        if let Some(g) = &self.gateway {
            let _ = g.send(v);
        }
    }

    // ---------------------------------------------------------------- gateway

    fn gateway_event(&mut self, event: gateway::Event) {
        match event {
            gateway::Event::Connected => {
                if let Some(r) = &mut self.roster {
                    r.set_notice("");
                }
            }
            gateway::Event::Disconnected(why) => {
                if let Some(r) = &mut self.roster {
                    r.set_notice(&tr::reconnecting(&why));
                } else if let Some(l) = &mut self.login {
                    l.busy(true, &tr::trying_to_connect(&why));
                }
            }
            gateway::Event::AuthFailed => self.disconnect(tr::session_expired()),
            gateway::Event::Dispatch(name, d) => self.dispatch(&name, &d),
        }
    }

    pub fn dispatch(&mut self, name: &str, d: &Value) {
        match name {
            "READY" => self.ready(d),
            "GUILD_CREATE" | "GUILD_SYNC" | "GUILD_UPDATE" => {
                self.add_guild(d);
                self.roster_dirty = true;
            }
            "GUILD_MEMBER_LIST_UPDATE" => {
                for op in model::array(d, "ops") {
                    for item in model::array(op, "items") {
                        let member = &item["member"];
                        if let Some(id) = self.add_member(d, member) {
                            if let Some(s) = member["presence"]["status"].as_str() {
                                self.presence.insert(id, s.to_string());
                            }
                        }
                    }
                }
                self.roster_dirty = true;
            }
            "GUILD_MEMBERS_CHUNK" => {
                for m in model::array(d, "members") {
                    self.add_member(d, m);
                }
                self.roster_dirty = true;
            }
            "GUILD_MEMBER_ADD" | "GUILD_MEMBER_UPDATE" => {
                self.add_member(d, d);
                self.roster_dirty = true;
            }
            "GUILD_MEMBER_REMOVE" => {
                if self.is_main(d) {
                    self.members.remove(d["user"]["id"].as_str().unwrap_or(""));
                }
                self.roster_dirty = true;
            }
            "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" | "GUILD_ROLE_UPDATE_BULK" => {
                self.add_role(d, &d["role"]);
                for r in model::array(d, "roles") {
                    self.add_role(d, r);
                }
                self.roster_dirty = true;
            }
            "GUILD_ROLE_DELETE" => {
                self.roles.remove(&model::str_of(d, "role_id"));
                self.roster_dirty = true;
            }
            "GUILD_EMOJIS_UPDATE" | "GUILD_STICKERS_UPDATE" => self.add_assets(&model::str_of(d, "guild_id"), d),
            "PRESENCE_UPDATE" => {
                self.add_presence(d);
                self.roster_dirty = true;
            }
            "MESSAGE_CREATE" => self.message_created(d),
            "MESSAGE_UPDATE" => self.message_updated(d),
            "MESSAGE_DELETE" => {
                if let Some(c) = self.chats.get_mut(&model::str_of(d, "channel_id")) {
                    c.view.remove(&model::str_of(d, "id"));
                }
            }
            "MESSAGE_DELETE_BULK" => {
                if let Some(c) = self.chats.get_mut(&model::str_of(d, "channel_id")) {
                    for id in model::array(d, "ids").iter().filter_map(Value::as_str) {
                        c.view.remove(id);
                    }
                }
            }
            "MESSAGE_REACTION_ADD" => self.reaction(d, Some(true)),
            "MESSAGE_REACTION_REMOVE" => self.reaction(d, Some(false)),
            "MESSAGE_REACTION_REMOVE_EMOJI" => self.reaction(d, None),
            "MESSAGE_REACTION_REMOVE_ALL" => {
                if let Some(c) = self.chats.get_mut(&model::str_of(d, "channel_id")) {
                    c.view
                        .update(&model::str_of(d, "message_id"), |e| e.msg.reactions = None);
                }
            }
            "MESSAGE_ACK" => {
                let channel = model::str_of(d, "channel_id");
                let seen = snowflake(&model::str_of(d, "message_id"));
                // The echo of marking as unread here must not clear the counter.
                if !(self.held.contains(&channel) && self.read.get(&channel) == Some(&seen)) {
                    self.held.remove(&channel);
                    self.read.insert(channel.clone(), seen);
                    self.unread.remove(&channel);
                    self.roster_dirty = true;
                }
            }
            "TYPING_START" => {
                let channel = model::str_of(d, "channel_id");
                let user = model::str_of(d, "user_id");
                if user != self.me.id {
                    if let Some(u) = parse_user(&d["member"]["user"]) {
                        self.put_user(u);
                    }
                    self.typing
                        .entry(channel.clone())
                        .or_default()
                        .insert(user, Instant::now());
                    self.chat_status(&channel);
                }
            }
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
                self.upsert_channel(d);
            }
            "CHANNEL_UPDATE_BULK" => {
                for c in model::array(d, "channels") {
                    self.upsert_channel(c);
                }
            }
            "CHANNEL_DELETE" => {
                let id = model::str_of(d, "id");
                self.channels.remove(&id);
                self.close_chat(&id);
                self.roster_dirty = true;
            }
            "CHANNEL_RECIPIENT_ADD" | "CHANNEL_RECIPIENT_REMOVE" => {
                let channel = model::str_of(d, "channel_id");
                if let Some(u) = parse_user(&d["user"]) {
                    let id = u.id.clone();
                    self.put_user(u);
                    if let Some(c) = self.channels.get_mut(&channel) {
                        c.recipients.retain(|r| *r != id);
                        if name == "CHANNEL_RECIPIENT_ADD" {
                            c.recipients.push(id);
                        }
                    }
                    self.roster_dirty = true;
                }
            }
            "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => {
                self.add_relationship(d);
                self.roster_dirty = true;
            }
            "RELATIONSHIP_REMOVE" => {
                self.relationships.remove(&model::str_of(d, "id"));
                self.roster_dirty = true;
            }
            "USER_UPDATE" => {
                if let Some(u) = parse_user(d) {
                    if u.id == self.me.id {
                        self.me = u.clone();
                    }
                    self.put_user(u);
                }
            }
            _ => {}
        }
    }

    fn ready(&mut self, d: &Value) {
        self.channels.clear();
        self.presence.clear();
        self.relationships.clear();
        self.read.clear();
        self.joined.clear();
        self.emotes.clear();
        self.stickers.clear();
        self.unread.clear();
        self.members.clear();
        self.roles.clear();
        self.guild = None;
        if let Some(me) = parse_user(&d["user"]) {
            self.put_user(me.clone());
            self.me = me;
        }
        for u in model::array(d, "users").iter().filter_map(parse_user) {
            self.put_user(u);
        }
        for c in model::array(d, "private_channels") {
            self.upsert_channel(c);
        }
        for g in model::array(d, "guilds") {
            self.add_guild(g);
        }
        for r in model::array(d, "relationships") {
            self.add_relationship(r);
        }
        for p in model::array(d, "presences") {
            self.add_presence(p);
        }
        for r in model::array(d, "read_states") {
            let id = model::str_of(r, "id");
            let seen = snowflake(&model::str_of(r, "last_message_id"));
            let mentions = r["mention_count"].as_u64().unwrap_or(0) as u32;
            if let Some(c) = self.channels.get(&id) {
                let newer = c.last_message_id.as_deref().map_or(0, snowflake) > seen;
                // In channels only mentions count; in private conversations, everything.
                let count = if c.is_text() {
                    mentions
                } else if newer {
                    mentions.max(1)
                } else {
                    0
                };
                if count > 0 {
                    self.unread.insert(id.clone(), count);
                }
            }
            self.read.insert(id, seen);
        }

        if let Some(l) = self.login.take() {
            DoubleWindow::delete(l.win);
        }
        if self.roster.is_none() {
            self.roster = Some(Roster::new(self.show(), self.cfg.main, self.tx));
            self.start_hidden = false;
        }
        let name = self.me.name().to_string();
        if let Some(r) = &mut self.roster {
            r.set_user(&self.me.id, &name);
            r.set_notice("");
        }
        self.subscribe_members();
        if self.status != 0 {
            self.set_status(self.status);
        }
        // After a full reconnection, reloads the open conversations.
        for id in self.chats.keys().cloned().collect::<Vec<_>>() {
            self.load_history(&id, None);
        }
        self.roster_dirty = true;
    }

    /// Requests the member list (with presence) of the main community.
    fn subscribe_members(&self) {
        let Some(guild) = &self.guild else { return };
        let channel = self
            .channels
            .values()
            .filter(|c| c.is_text() && c.guild_id.as_ref() == Some(guild))
            .min_by_key(|c| (c.position, snowflake(&c.id)));
        let Some(channel) = channel else { return };
        let mut lists = serde_json::Map::new();
        lists.insert(
            channel.id.clone(),
            json!([[0, 99], [100, 199], [200, 299], [300, 399], [400, 499]]),
        );
        let mut subscriptions = serde_json::Map::new();
        subscriptions.insert(
            guild.clone(),
            json!({ "active": true, "typing": true, "member_list_channels": lists }),
        );
        self.command(json!({ "op": 14, "d": { "subscriptions": subscriptions } }));
    }

    fn add_guild(&mut self, g: &Value) {
        let Some(id) = model::opt_str(g, "id") else { return };
        if g["unavailable"].as_bool() == Some(true) {
            return;
        }
        let first = self.guild.is_none();
        self.guild.get_or_insert(id.clone());
        if let Some(name) = model::opt_str(g, "name").or_else(|| model::opt_str(&g["properties"], "name")) {
            self.guild_names.insert(id.clone(), name);
        }
        if let Some(at) = g["joined_at"].as_str().and_then(snowflake_at) {
            self.joined.insert(id.clone(), at);
        }
        // Partial events may omit the field; null means a server without a logo.
        let icon = g.get("icon").or_else(|| g["properties"].get("icon"));
        if let Some(icon) = icon.filter(|_| self.guild.as_ref() == Some(&id)) {
            self.set_logo(icon.as_str().and_then(|hash| photos::logo_url(&id, hash)));
        }
        for c in model::array(g, "channels") {
            if let Some(mut channel) = parse_channel(c) {
                channel.guild_id = Some(id.clone());
                self.channels.insert(channel.id.clone(), channel);
            }
        }
        self.add_assets(&id, g);
        let owner = json!({ "guild_id": id });
        for r in model::array(g, "roles") {
            self.add_role(&owner, r);
        }
        for m in model::array(g, "members") {
            self.add_member(&owner, m);
        }
        if first && self.roster.is_some() {
            self.subscribe_members();
        }
    }

    fn set_logo(&mut self, url: Option<String>) {
        if self.logo == url {
            return;
        }
        match &url {
            Some(url) => self.images.request(url.clone()),
            None => self.tray.set_logo(None),
        }
        self.logo = url;
    }

    /// Whether an event concerns the main server.
    fn is_main(&self, event: &Value) -> bool {
        event["guild_id"].as_str().is_none_or(|id| self.guild.as_deref() == Some(id))
    }

    fn add_assets(&mut self, guild: &str, v: &Value) {
        for (key, map) in [("emojis", &mut self.emotes), ("stickers", &mut self.stickers)] {
            if v[key].is_array() {
                let list = model::array(v, key).iter().filter_map(|a| Asset::deserialize(a).ok()).collect();
                map.insert(guild.to_string(), list);
            }
        }
    }

    fn add_role(&mut self, event: &Value, r: &Value) {
        let Some(id) = model::opt_str(r, "id").filter(|_| self.is_main(event)) else { return };
        // The role with the server's id is everyone's role ("everyone").
        let hoist = r["hoist"].as_bool() == Some(true) && self.guild.as_ref() != Some(&id);
        let position = r["hoist_position"].as_i64().or(r["position"].as_i64()).unwrap_or(0);
        let rank = r["position"].as_i64().unwrap_or(0);
        let color = r["color"].as_u64().unwrap_or(0) as u32;
        self.roles.insert(id, Role { name: model::str_of(r, "name"), hoist, position, rank, color });
    }

    /// Color of the person's highest colored role in the main server.
    fn name_color(&self, user: &str) -> Option<u32> {
        let roles = self.members.get(user)?.iter();
        roles
            .filter_map(|id| Some((self.roles.get(id).filter(|r| r.color != 0)?, id)))
            .max_by_key(|(role, id)| (role.rank, std::cmp::Reverse(snowflake(id))))
            .map(|(role, _)| role.color)
    }

    /// Name color inside a conversation: only server channels have roles.
    fn author_color(&self, channel: &str, user: &str) -> Option<u32> {
        let guild = self.channels.get(channel)?.guild_id.as_ref()?;
        self.name_color(user).filter(|_| self.guild.as_ref() == Some(guild))
    }

    /// Applies to the open conversations roles that arrived or changed.
    fn recolor_chats(&mut self) {
        let mut chats = std::mem::take(&mut self.chats);
        for (id, chat) in &mut chats {
            chat.view.recolor(|user| self.author_color(id, user));
        }
        self.chats = chats;
    }

    /// `event` tells which server the member belongs to.
    fn add_member(&mut self, event: &Value, m: &Value) -> Option<String> {
        let user = parse_user(&m["user"])?;
        let id = user.id.clone();
        // In READY a member may carry only the id; don't erase a known name.
        if !user.username.is_empty() || !self.users.contains_key(&id) {
            self.put_user(user);
        }
        if self.is_main(event) {
            let roles = self.members.entry(id.clone()).or_default();
            if m["roles"].is_array() {
                *roles = model::array(m, "roles").iter().filter_map(|r| r.as_str().map(str::to_string)).collect();
            }
        }
        Some(id)
    }

    fn add_presence(&mut self, p: &Value) {
        let id = model::str_of(&p["user"], "id");
        if let Some(s) = p["status"].as_str() {
            self.presence.insert(id.clone(), s.to_string());
        }
        if let Some(u) = parse_user(&p["user"]).filter(|u| !u.username.is_empty()) {
            self.put_user(u);
        }
    }

    fn add_relationship(&mut self, r: &Value) {
        let id = model::str_of(r, "id");
        if let Some(u) = parse_user(&r["user"]) {
            self.put_user(u);
        }
        self.relationships
            .insert(id, r["type"].as_i64().unwrap_or(0));
    }

    fn upsert_channel(&mut self, v: &Value) -> Option<String> {
        for u in model::array(v, "recipients").iter().filter_map(parse_user) {
            self.put_user(u);
        }
        let mut channel = parse_channel(v)?;
        let id = channel.id.clone();
        if let Some(old) = self.channels.get(&id) {
            if channel.recipients.is_empty() {
                channel.recipients = old.recipients.clone();
            }
            channel.guild_id = channel.guild_id.or_else(|| old.guild_id.clone());
            channel.last_message_id = channel.last_message_id.or_else(|| old.last_message_id.clone());
        }
        self.channels.insert(id.clone(), channel);
        self.roster_dirty = true;
        Some(id)
    }

    fn put_user(&mut self, user: User) {
        photos::set(&user.id, user.avatar.as_deref());
        self.users.insert(user.id.clone(), user);
    }

    fn user_name(&self, id: &str) -> String {
        self.users
            .get(id)
            .map_or_else(|| id.to_string(), |u| u.name().to_string())
    }

    fn title(&self, c: &Channel) -> String {
        match c.kind {
            CHANNEL_DM | CHANNEL_GROUP if c.name.is_empty() => {
                let names: Vec<String> = c
                    .recipients
                    .iter()
                    .filter(|r| **r != self.me.id)
                    .map(|r| self.user_name(r))
                    .collect();
                if names.is_empty() {
                    tr::group().into()
                } else {
                    names.join(", ")
                }
            }
            CHANNEL_TEXT | CHANNEL_NEWS => format!("# {}", c.name),
            _ => c.name.clone(),
        }
    }

    /// Short text of a message, for quotes and notifications.
    fn summary(&self, msg: &Message) -> String {
        let text = markdown::plain(&self.readable(msg, false));
        if !text.is_empty() {
            text
        } else if msg.stickers.iter().flatten().next().is_some() {
            tr::sticker_tag().into()
        } else {
            tr::attachment_tag().into()
        }
    }

    fn entry(&self, mut msg: Message) -> Entry {
        let mine = msg.author.id == self.me.id;
        let mut body = self.readable(&msg, true);
        // GIFs and images from links show up as attachments, downloaded by the server.
        for e in msg.embeds.take().into_iter().flatten().filter(|e| matches!(e.kind.as_str(), "gifv" | "image")) {
            let Some(mut a) = e.thumbnail.or(e.image).filter(Attachment::is_image) else { continue };
            let source = a.url.take().unwrap_or_default();
            let path = source.split(['?', '#']).next().unwrap_or_default();
            a.filename = path.rsplit('/').next().unwrap_or_default().to_string();
            a.url = a.proxy_url.clone().or(Some(source));
            msg.attachments.get_or_insert_with(Vec::new).push(a);
            if e.url.is_some_and(|url| url.trim_end_matches('/') == body.trim().trim_end_matches('/')) {
                body.clear();
            }
        }
        let quote = msg.referenced_message.as_deref().map(|r| {
            photos::set(&r.author.id, r.author.avatar.as_deref());
            let plain = markdown::plain(&self.readable(r, false)).replace('\n', " ");
            let media = plain.trim().is_empty();
            let text = match media {
                false => plain.chars().take(200).collect(),
                true if r.stickers.iter().flatten().next().is_some() => tr::sticker_tag().into(),
                true => tr::has_media().into(),
            };
            Quote {
                id: r.id.clone(),
                author_id: r.author.id.clone(),
                author: r.author.name().to_string(),
                color: self.author_color(&msg.channel_id, &r.author.id),
                text,
                media,
            }
        });
        let mut time = win::local_time(&msg.timestamp);
        if msg.edited_timestamp.is_some() {
            time.push_str(tr::edited());
        }
        Entry {
            author: msg.author.name().to_string(),
            color: self.author_color(&msg.channel_id, &msg.author.id),
            mine,
            day: win::local_day(&msg.timestamp),
            time,
            body,
            notice: self.notice(&msg).is_some(),
            quote,
            msg,
        }
    }

    /// Sentence for a system notice, which arrives without ready-made text.
    fn notice(&self, msg: &Message) -> Option<String> {
        let text = msg.text();
        let other = msg.mentions.iter().flatten().next();
        let name = other.map_or(tr::someone(), User::name);
        let what = match msg.kind {
            1 => tr::added_to_group(name),
            2 if other.is_some_and(|u| u.id == msg.author.id) => tr::left_group().into(),
            2 => tr::removed_from_group(name),
            3 => tr::started_call().into(),
            4 if text.is_empty() => tr::renamed_group().into(),
            4 => tr::renamed_group_to(text),
            5 => tr::changed_icon().into(),
            6 => tr::pinned().into(),
            7 => tr::joined().into(),
            12 => tr::follows_news(text),
            18 => tr::created_thread(text),
            _ => return None,
        };
        Some(format!("{} {what}", msg.author.name()))
    }

    /// Text with mentions, channels and emotes in readable form. With `images`,
    /// emotes are marked to be turned into images.
    fn readable(&self, msg: &Message, images: bool) -> String {
        if let Some(notice) = self.notice(msg) {
            return notice;
        }
        let text = msg.text();
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = rest.find('<') {
            out.push_str(&rest[..start]);
            rest = &rest[start..];
            let replaced = rest.find('>').and_then(|end| {
                let inner = &rest[1..end];
                let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
                if let Some(id) = inner.strip_prefix('@') {
                    let id = id.trim_start_matches('!');
                    if digits(id) {
                        let name = msg
                            .mentions
                            .iter()
                            .flatten()
                            .find(|u| u.id == id)
                            .map_or_else(|| self.user_name(id), |u| u.name().to_string());
                        return Some((format!("@{name}"), end));
                    }
                    if let Some(id) = id.strip_prefix('&').filter(|s| digits(s)) {
                        let name = self.roles.get(id).map_or(tr::role(), |r| r.name.as_str());
                        return Some((format!("@{name}"), end));
                    }
                } else if let Some(id) = inner.strip_prefix('#').filter(|s| digits(s)) {
                    let name = self.channels.get(id).map_or(tr::channel(), |c| c.name.as_str());
                    return Some((format!("#{name}"), end));
                } else if let Some(custom) = inner.strip_prefix("a:").or_else(|| inner.strip_prefix(':')) {
                    if let Some((name, id)) = custom.split_once(':') {
                        if digits(id) {
                            let mark = chatview::emote_mark(id, inner.starts_with('a'));
                            return Some((if images { mark } else { format!(":{name}:") }, end));
                        }
                    }
                }
                None
            });
            match replaced {
                Some((s, end)) => {
                    out.push_str(&s);
                    rest = &rest[end + 1..];
                }
                None => {
                    out.push('<');
                    rest = &rest[1..];
                }
            }
        }
        out.push_str(rest);
        out
    }

    fn message_created(&mut self, d: &Value) {
        let Ok(msg) = Message::deserialize(d) else { return };
        let channel = msg.channel_id.clone();
        let author = msg.author.id.clone();
        if !msg.author.username.is_empty() {
            self.put_user(msg.author.clone());
        }
        if let Some(t) = self.typing.get_mut(&channel) {
            t.remove(&author);
        }
        let Some(c) = self.channels.get_mut(&channel) else { return };
        c.last_message_id = Some(msg.id.clone());
        let private = matches!(c.kind, CHANNEL_DM | CHANNEL_GROUP);
        let mine = author == self.me.id;
        let roles = self.members.get(&self.me.id);
        let mentioned = d["mention_everyone"].as_bool() == Some(true)
            || model::array(d, "mention_roles").iter().any(|r| roles.is_some_and(|mine| mine.iter().any(|m| r == m)))
            || msg.mentions.iter().flatten().any(|u| u.id == self.me.id);
        let id = msg.id.clone();
        let sender = msg.author.name().to_string();
        let preview = self.summary(&msg);
        let entry = self.chats.contains_key(&channel).then(|| self.entry(msg));
        // "Busy" silences everything but the counters.
        let quiet = STATUSES[self.status] == "dnd";
        let mut seen = false;
        if let (Some(chat), Some(entry)) = (self.chats.get_mut(&channel), entry) {
            chat.view.push(entry);
            seen = win::is_foreground(chat.win.raw_handle() as _);
        }
        if mine {
            self.held.remove(&channel);
            self.unread.remove(&channel);
            self.read.insert(channel.clone(), snowflake(&id));
        } else if seen && !self.held.contains(&channel) {
            self.mark_read(&channel, &id);
        } else if private || mentioned {
            *self.unread.entry(channel.clone()).or_default() += 1;
            if !quiet {
                let popup = dialogs::POPUPS.get(self.cfg.popup as usize).copied().flatten();
                if let Some(how) = popup.filter(|_| private && !self.chats.contains_key(&channel)) {
                    self.create_chat(&channel, how);
                }
                if self.cfg.notifications {
                    let title = match self.channels.get(&channel) {
                        Some(c) if c.kind != CHANNEL_DM => tr::sender_in(&sender, self.title(c)),
                        _ => sender,
                    };
                    self.tray.balloon(&title, &preview, &channel);
                }
            }
        }
        if !mine && !seen && !quiet {
            // Channels without a mention only notify if their window is open.
            let chat = self.chats.get(&channel).filter(|c| !c.docked).map(|c| &c.win);
            let main = self.roster.as_ref().map(|r| &r.win).filter(|_| private || mentioned);
            if let Some(w) = chat.or(main) {
                win::notify(w.raw_handle() as _, self.cfg.sound);
            }
        }
        self.chat_status(&channel);
        self.roster_dirty = true;
    }

    fn message_updated(&mut self, d: &Value) {
        let Ok(msg) = Message::deserialize(d) else { return };
        if !self.chats.contains_key(&msg.channel_id) {
            return;
        }
        let channel = msg.channel_id.clone();
        let id = msg.id.clone();
        let entry = self.entry(msg);
        if let Some(c) = self.chats.get_mut(&channel) {
            c.view.update(&id, |e| {
                // The update does not say which reactions are the user's.
                let reactions = e.msg.reactions.take();
                let quote = e.quote.take();
                *e = entry;
                e.msg.reactions = reactions;
                e.quote = e.quote.take().or(quote);
            });
        }
    }

    fn reaction(&mut self, d: &Value, add: Option<bool>) {
        let Ok(emoji) = ReactionEmoji::deserialize(&d["emoji"]) else { return };
        let mine = d["user_id"].as_str() == Some(self.me.id.as_str());
        let Some(chat) = self.chats.get_mut(&model::str_of(d, "channel_id")) else { return };
        chat.view.update(&model::str_of(d, "message_id"), |e| {
            let list = e.msg.reactions.get_or_insert_with(Vec::new);
            let at = list.iter().position(|r| r.emoji.same(&emoji));
            match (add, at) {
                (Some(true), Some(i)) => {
                    // The user's own reaction may already have been counted.
                    if !(mine && list[i].me == Some(true)) {
                        list[i].count += 1;
                    }
                    if mine {
                        list[i].me = Some(true);
                    }
                }
                (Some(true), None) => list.push(Reaction {
                    emoji,
                    count: 1,
                    me: Some(mine),
                }),
                (Some(false), Some(i)) => {
                    list[i].count -= 1;
                    if mine {
                        list[i].me = Some(false);
                    }
                    if list[i].count <= 0 {
                        list.remove(i);
                    }
                }
                (None, Some(i)) => {
                    list.remove(i);
                }
                _ => {}
            }
        });
    }

    // ---------------------------------------------------------------- list

    fn fill_roster(&mut self) {
        let Some(roster) = &self.roster else { return };
        let needle = roster.filter.value().trim().to_lowercase();
        let lines = match roster.tab() {
            Tab::Server => self.server_lines(&needle),
            Tab::Members => self.member_lines(&needle),
        };
        let (mut server, mut direct) = (0, 0);
        for (id, count) in &self.unread {
            match self.channels.get(id).map(Channel::is_text) {
                Some(true) => server += count,
                Some(false) => direct += count,
                None => {}
            }
        }
        let requests = self.relationships.values().filter(|&&t| t == REL_INCOMING).count() as u32;
        let total = server + direct;
        let fresh = self.channels.values().any(|c| self.is_fresh(c));
        let name = self.guild.as_ref().and_then(|g| self.guild_names.get(g));
        let name = name.map_or("Fluxer Lite", String::as_str);
        self.tray.update(name, total);
        if let Some(r) = &mut self.roster {
            r.fill(lines, [(server, fresh), (direct + requests, false)]);
            r.set_title(name);
            r.win.set_label(&if total > 0 {
                format!("({total}) {name}")
            } else {
                name.to_string()
            });
        }
    }

    /// Adds a collapsible section. During a search everything stays open.
    fn add_section(&self, lines: &mut Vec<Line>, key: &str, title: &str, mut items: Vec<Line>, needle: &str) {
        if items.is_empty() {
            return;
        }
        let closed = needle.is_empty() && self.collapsed.contains(key);
        lines.push(Line {
            row: Row::Section(key.to_string()),
            color: None,
            text: title.to_string(),
            unread: if closed { items.iter().map(|l| l.unread).sum() } else { 0 },
            fresh: closed && items.iter().any(|l| l.fresh),
            status: "",
            closed,
            news: false,
        });
        if !closed {
            lines.append(&mut items);
        }
    }

    fn unread_of(&self, channel: &str) -> u32 {
        self.unread.get(channel).copied().unwrap_or(0)
    }

    /// Server channel with messages not yet seen.
    fn is_fresh(&self, c: &Channel) -> bool {
        let joined = || self.joined.get(c.guild_id.as_ref()?);
        let seen = self.read.get(&c.id).or_else(joined).copied().unwrap_or(0);
        c.is_text() && c.last_message_id.as_deref().map_or(0, snowflake) > seen
    }

    /// Text channels, grouped by server and category.
    fn server_lines(&self, needle: &str) -> Vec<Line> {
        let mut channels: Vec<(&String, Option<&Channel>, &Channel)> = self
            .channels
            .values()
            .filter(|c| c.is_text() && c.name.to_lowercase().contains(needle))
            .filter_map(|c| {
                let category = c.parent_id.as_ref().and_then(|p| self.channels.get(p));
                Some((c.guild_id.as_ref()?, category, c))
            })
            .collect();
        // Channels without a category come before categories, as in the official client.
        channels.sort_by_key(|(guild, category, c)| {
            (
                self.guild.as_ref() != Some(*guild),
                snowflake(guild),
                category.map(|p| (p.position, snowflake(&p.id))),
                c.position,
                snowflake(&c.id),
            )
        });
        let mut lines = Vec::new();
        for group in channels.chunk_by(|a, b| a.0 == b.0 && a.1.map(|c| &c.id) == b.1.map(|c| &c.id)) {
            let (guild, category, _) = group[0];
            let name = self.guild_names.get(guild).map_or(tr::channels(), String::as_str);
            let (key, title) = match category {
                Some(c) if self.guild_names.len() > 1 => (&c.id, format!("{name} / {}", c.name)),
                Some(c) => (&c.id, c.name.clone()),
                None => (guild, name.to_string()),
            };
            let mut items: Vec<Line> = group
                .iter()
                .map(|(_, _, c)| Line {
                    row: Row::Text(c.id.clone()),
                    color: None,
                    text: c.name.clone(),
                    unread: self.unread_of(&c.id),
                    fresh: self.is_fresh(c),
                    status: "",
                    closed: false,
                    news: c.kind == CHANNEL_NEWS,
                })
                .collect();
            // Channels without a category sit loose at the top, unless there is more than
            // one server to tell apart.
            if category.is_none() && self.guild_names.len() <= 1 {
                lines.append(&mut items);
            } else {
                self.add_section(&mut lines, key, &title, items, needle);
            }
        }
        lines
    }

    /// Position in the role list under which a person appears: the highest hoisted one.
    fn section_of(&self, user: &str) -> Option<(std::cmp::Reverse<i64>, u64, &String)> {
        let roles = self.members.get(user)?.iter();
        roles
            .filter_map(|id| Some((self.roles.get(id).filter(|r| r.hoist)?, id)))
            .map(|(role, id)| (std::cmp::Reverse(role.position), snowflake(id), id))
            .min()
    }

    /// Server people split by role, as in the official client: those offline are
    /// grouped at the end. Unread messages and groups come first.
    fn member_lines(&self, needle: &str) -> Vec<Line> {
        let mut lines = Vec::new();
        let person = |id: &String, text: String, unread: u32| Line {
            row: Row::User(id.clone()),
            color: self.name_color(id),
            text,
            unread,
            fresh: false,
            status: match self.presence.get(id).map(String::as_str) {
                Some("online") => "online",
                Some("idle") => "idle",
                Some("dnd") => "dnd",
                _ => "offline",
            },
            closed: false,
            news: false,
        };

        let requests = self
            .relationships
            .iter()
            .filter(|(_, &t)| t == REL_INCOMING)
            .map(|(id, _)| person(id, self.user_name(id), 0))
            .filter(|l| l.text.to_lowercase().contains(needle))
            .collect();
        self.add_section(&mut lines, "requests", tr::friend_requests(), requests, needle);

        // Server members, friends and anyone with an open conversation.
        let mut people: HashMap<&String, u32> = self.members.keys().map(|id| (id, 0)).collect();
        people.extend(self.relationships.iter().filter(|(_, &t)| t == REL_FRIEND).map(|(id, _)| (id, 0)));
        for c in self.channels.values().filter(|c| c.kind == CHANNEL_DM) {
            for id in &c.recipients {
                *people.entry(id).or_default() += self.unread_of(&c.id);
            }
        }
        people.remove(&self.me.id);
        let mut people: Vec<Line> = people
            .into_iter()
            .map(|(id, unread)| person(id, self.user_name(id), unread))
            .filter(|l| l.text.to_lowercase().contains(needle))
            .collect();
        people.sort_by_cached_key(|l| l.text.to_lowercase());
        let (new, rest): (Vec<_>, Vec<_>) = people.into_iter().partition(|l| l.unread > 0);
        // Friends and conversations with people who are not (or no longer) in the server.
        let (inside, outside): (Vec<_>, Vec<_>) =
            rest.into_iter().partition(|l| matches!(&l.row, Row::User(id) if self.members.contains_key(id)));
        let (online, offline): (Vec<_>, Vec<_>) = inside.into_iter().partition(|l| l.status != "offline");
        let mut sections: BTreeMap<_, Vec<Line>> = BTreeMap::new();
        for line in online {
            let Row::User(id) = &line.row else { continue };
            // Without a hoisted role, the person goes to "Online", after the roles.
            let section = self.section_of(id);
            sections.entry((section.is_none(), section)).or_default().push(line);
        }

        let mut groups: Vec<&Channel> = self.channels.values().filter(|c| c.kind == CHANNEL_GROUP).collect();
        groups.sort_by_key(|c| {
            std::cmp::Reverse(snowflake(c.last_message_id.as_deref().unwrap_or(&c.id)))
        });
        let groups = groups
            .into_iter()
            .map(|c| Line {
                row: Row::Group(c.id.clone()),
                color: None,
                text: self.title(c),
                unread: self.unread_of(&c.id),
                fresh: false,
                status: "",
                closed: false,
                news: false,
            })
            .filter(|l| l.text.to_lowercase().contains(needle))
            .collect();

        self.add_section(&mut lines, "new", tr::new_messages(), new, needle);
        self.add_section(&mut lines, "groups", tr::groups(), groups, needle);
        for ((_, section), people) in sections {
            let role = section.and_then(|(_, _, id)| Some((id.as_str(), self.roles.get(id)?.name.as_str())));
            let (key, name) = role.unwrap_or(("online", tr::online()));
            self.add_section(&mut lines, key, &format!("{name} ({})", people.len()), people, needle);
        }
        let title = format!("{} ({})", tr::offline(), offline.len());
        self.add_section(&mut lines, "offline", &title, offline, needle);
        self.add_section(&mut lines, "outside", tr::outside_server(), outside, needle);
        lines
    }

    fn mark_all_read(&mut self, channel: &str) {
        self.held.remove(channel);
        if let Some(last) = self.channels.get(channel).and_then(|c| c.last_message_id.clone()) {
            self.mark_read(channel, &last);
        }
    }

    fn roster_menu(&mut self, row: Row) {
        match row {
            Row::Text(id) | Row::Group(id) => {
                let items = [Item::new(tr::open_chat(), Icon::Message), Item::new(tr::mark_read(), Icon::Check)];
                match menu::popup(&items) {
                    Some(0) => self.open_chat(&id),
                    Some(1) => self.mark_all_read(&id),
                    _ => {}
                }
            }
            Row::User(id) => {
                let (label, accept) = match self.relationships.get(&id) {
                    Some(&REL_FRIEND) => (tr::already_friend(), None),
                    Some(&REL_INCOMING) => (tr::accept_friend(), Some(true)),
                    Some(&REL_OUTGOING) => (tr::friend_sent(), None),
                    _ => (tr::add_friend(), Some(false)),
                };
                // Without anything to do, the friendship line only informs.
                let friendship = Item::new(label, Icon::UserPlus).inert(accept.is_none());
                let mut items = vec![Item::new(tr::send_message(), Icon::Message), friendship];
                let unread = self.dm_with(&id).filter(|c| self.unread.contains_key(c));
                if unread.is_some() {
                    items.push(Item::new(tr::mark_read(), Icon::Check));
                }
                match menu::popup(&items) {
                    Some(0) => self.open_user(id),
                    Some(1) => {
                        if let (Some(accept), Some(api)) = (accept, self.api.clone()) {
                            spawn(self.tx, move |_| alert_on_error(api.friend(&id, accept)));
                        }
                    }
                    Some(2) => self.mark_all_read(&unread.unwrap_or_default()),
                    _ => {}
                }
            }
            Row::Section(_) => {}
        }
    }

    /// Channel of the private conversation with a person, if it already exists.
    fn dm_with(&self, user: &String) -> Option<String> {
        self.channels
            .values()
            .find(|c| c.kind == CHANNEL_DM && c.recipients.contains(user))
            .map(|c| c.id.clone())
    }

    fn open_user(&mut self, user: String) {
        if let Some(id) = self.dm_with(&user) {
            self.open_chat(&id);
        } else if let Some(api) = self.api.clone() {
            spawn(self.tx, move |_| {
                Some(Msg::OpenChannel(api.open_dm(&user).map_err(|e| e.to_string())))
            });
        }
    }

    /// People who can be picked for a group: (id, name).
    fn candidates(&self, exclude: &[String]) -> Vec<(String, String)> {
        let mut ids: HashSet<&String> = self.members.keys().collect();
        ids.extend(self.relationships.iter().filter(|(_, &t)| t == REL_FRIEND).map(|(i, _)| i));
        let mut list: Vec<(String, String)> = ids
            .into_iter()
            .filter(|id| **id != self.me.id && !exclude.contains(id))
            .map(|id| (id.clone(), self.user_name(id)))
            .collect();
        list.sort_by_key(|(_, n)| n.to_lowercase());
        list
    }

    fn new_group(&mut self) {
        let people = self.candidates(&[]);
        let Some(chosen) = dialogs::pick_users(tr::group_members_picker(), &people) else {
            return;
        };
        if let Some(api) = self.api.clone() {
            if let Some(r) = &mut self.roster {
                r.set_notice(tr::creating_group());
            }
            spawn(self.tx, move |_| {
                Some(Msg::OpenChannel(api.create_group(&chosen).map_err(|e| e.to_string())))
            });
        }
    }

    // ---------------------------------------------------------------- conversations

    /// At the center of the screen; the following ones slightly offset.
    fn chat_position(&self) -> (i32, i32) {
        let (w, h) = ChatWindow::SIZE;
        let screen = self.roster.as_ref().map_or(0, |r| r.win.screen_num());
        let (left, top, width, height) = app::screen_work_area(screen);
        let open = self.chats.values().filter(|c| !c.docked).count();
        let step = (open % 6) as i32 * 28;
        let x = (left + (width - w) / 2 + step).min(left + width - w);
        let y = (top + (height - h) / 2 + step).min(top + height - h);
        (x.max(left), y.max(top))
    }

    fn open_chat(&mut self, id: &str) {
        let known = self.chats.contains_key(id);
        if !known {
            self.create_chat(id, Show::Active);
        }
        let Some(c) = self.chats.get_mut(id) else { return };
        let _ = c.input.take_focus();
        if c.docked {
            self.show_main();
        } else if known {
            c.win.show();
            win::restore(c.win.raw_handle() as _);
        }
        if known {
            return;
        }
        self.mark_all_read(id);
    }

    fn create_chat(&mut self, id: &str, how: Show) {
        let Some(channel) = self.channels.get(id) else { return };
        let (text, group) = (channel.is_text(), channel.kind == CHANNEL_GROUP);
        let title = self.title(channel);
        let mut chat = if text {
            // Only one channel at a time stays open in the main window.
            let old = self.chats.iter().find(|(_, c)| c.docked).map(|(id, _)| id.clone());
            if let Some(old) = old {
                self.remove_chat(&old);
            }
            let Some(r) = &mut self.roster else { return };
            r.dock.begin();
            let chat = ChatWindow::docked(r.win.clone(), id, &title, self.tx);
            r.dock.end();
            r.set_open(Some(id));
            chat
        } else {
            let at = self.chat_position();
            ChatWindow::new(id, &title, group, at, how, self.tx)
        };
        if let Some(text) = self.drafts.remove(id) {
            chat.insert(&text);
        }
        self.chats.insert(id.to_string(), chat);
        self.load_history(id, None);
    }

    fn close_chat(&mut self, id: &str) {
        if self.remove_chat(id) {
            if let Some(r) = &mut self.roster {
                r.set_open(None);
            }
        }
    }

    /// Discards the conversation and tells whether it occupied the main window.
    fn remove_chat(&mut self, id: &str) -> bool {
        let Some(c) = self.chats.remove(id) else { return false };
        // An unfinished edit is dropped; the draft is what was typed before it.
        let text = c.editing.as_ref().map_or_else(|| c.input.value(), |(_, draft)| draft.clone());
        if !text.trim().is_empty() {
            self.drafts.insert(id.to_string(), text);
        }
        if c.docked {
            Flex::delete(c.body);
        } else {
            DoubleWindow::delete(c.win);
        }
        c.docked
    }

    fn load_history(&mut self, channel: &str, before: Option<String>) {
        let Some(api) = self.api.clone() else { return };
        let channel = channel.to_string();
        spawn(self.tx, move |_| {
            let result = api
                .messages(&channel, before.as_deref())
                .map_err(|e| e.to_string());
            Some(Msg::History {
                older: before.is_some(),
                channel,
                result,
            })
        });
    }

    fn history(&mut self, channel: &str, older: bool, result: Result<Vec<Message>, String>) {
        if !self.chats.contains_key(channel) {
            return;
        }
        match result {
            Ok(list) => {
                let more = list.len() >= 50;
                let entries: Vec<Entry> = list.into_iter().map(|m| self.entry(m)).collect();
                if let Some(c) = self.chats.get_mut(channel) {
                    if older {
                        c.view.prepend(entries, more);
                    } else {
                        c.view.set_history(entries, more);
                    }
                }
                self.seek(channel);
            }
            Err(e) => {
                self.seeking.remove(channel);
                if let Some(c) = self.chats.get_mut(channel) {
                    c.view.set_loading(false);
                }
                alert(&tr::load_failed(e));
            }
        }
    }

    /// Goes to a replied message, loading older history until it shows up.
    fn seek(&mut self, channel: &str) {
        let Some((message, pages)) = self.seeking.remove(channel) else { return };
        let Some(c) = self.chats.get_mut(channel) else { return };
        if c.view.jump(&message) {
            return;
        }
        if pages == 0 || !c.view.has_more() {
            alert(tr::original_not_found());
            return;
        }
        self.seeking.insert(channel.to_string(), (message, pages - 1));
        // A page already on its way continues the search when it arrives.
        if !c.view.is_loading() {
            if let Some(oldest) = c.view.oldest_id() {
                c.view.set_loading(true);
                self.load_history(channel, Some(oldest));
            }
        }
    }

    fn mark_read(&mut self, channel: &str, message: &str) {
        self.unread.remove(channel);
        self.roster_dirty = true;
        let n = snowflake(message);
        if self.read.get(channel).is_some_and(|&seen| seen >= n) {
            return;
        }
        self.read.insert(channel.to_string(), n);
        if let Some(api) = self.api.clone() {
            let (channel, message) = (channel.to_string(), message.to_string());
            spawn(self.tx, move |_| {
                let _ = api.ack(&channel, &message);
                None
            });
        }
    }

    fn chat_status(&mut self, channel: &str) {
        let names: Vec<String> = self
            .typing
            .get(channel)
            .map(|t| t.keys().map(|u| self.user_name(u)).collect())
            .unwrap_or_default();
        let typing = match names.len() {
            0 => String::new(),
            1 => tr::one_typing(&names[0]),
            2 | 3 => tr::some_typing(names.join(", ")),
            _ => tr::several_typing().into(),
        };
        if let Some(c) = self.chats.get_mut(channel) {
            c.set_status(&typing);
        }
    }

    /// Saves the main window size if the user changed it.
    fn remember_size(&mut self) {
        let Some(now) = self.roster.as_ref().map(Roster::size) else { return };
        let old = self.cfg.main;
        // On scaled screens, rounding may differ by one pixel.
        let moved = |a: i32, b: i32| (a - b).abs() > 1;
        if moved(now.list, old.list) || moved(now.channel, old.channel) || moved(now.height, old.height) {
            self.cfg.main = now;
            self.cfg.save();
        }
    }

    fn tick(&mut self) {
        self.remember_size();
        if let Some(v) = self.viewer.as_mut().and_then(|v| v.video.as_mut()) {
            v.tick();
        }
        let mut changed = Vec::new();
        for (channel, users) in &mut self.typing {
            let before = users.len();
            users.retain(|_, at| at.elapsed() < TYPING_TTL);
            if users.len() != before {
                changed.push(channel.clone());
            }
        }
        for c in changed {
            self.chat_status(&c);
        }
        // Marks as read the conversation that came back to the foreground.
        let focused: Vec<(String, String)> = self
            .chats
            .iter()
            .filter(|(id, _)| {
                !self.held.contains(*id)
                    && (self.unread.contains_key(*id) || self.channels.get(*id).is_some_and(|c| self.is_fresh(c)))
            })
            .filter(|(_, c)| win::is_foreground(c.win.raw_handle() as _))
            .filter_map(|(id, c)| {
                let newest = c.view.newest_id()?;
                let last = self.channels.get(id).and_then(|c| c.last_message_id.clone());
                Some((id.clone(), last.unwrap_or(newest)))
            })
            .collect();
        for (channel, message) in focused {
            self.mark_read(&channel, &message);
        }
        let mut windows: Vec<_> = self
            .chats
            .iter()
            .filter(|(_, c)| !c.docked)
            .map(|(id, c)| (c.win.raw_handle() as _, self.unread_of(id)))
            .collect();
        if let Some(r) = &self.roster {
            windows.push((r.win.raw_handle() as _, self.unread.values().sum()));
        }
        self.badges.update(&windows);
    }

    fn chat_command(&mut self, channel: String, cmd: ChatCmd) {
        if !self.chats.contains_key(&channel) {
            return;
        }
        match cmd {
            ChatCmd::Escape => match self.chats.get_mut(&channel).filter(|c| c.picking() || c.suggesting()) {
                Some(c) => {
                    c.close_picker();
                    c.suggest(Vec::new());
                }
                None => {
                    if self.chats.get_mut(&channel).is_some_and(|c| c.cancel_edit()) {
                        self.chat_status(&channel);
                    } else {
                        self.close_chat(&channel);
                    }
                }
            },
            ChatCmd::Close => self.close_chat(&channel),
            ChatCmd::Send => self.send_text(&channel),
            ChatCmd::Attach => {
                let mut chooser = dialog::NativeFileChooser::new(dialog::NativeFileChooserType::BrowseMultiFile);
                chooser.set_title(tr::send_files_title());
                chooser.show();
                let files = chooser.filenames();
                if !files.is_empty() {
                    self.send_files(&channel, files, None);
                }
            }
            ChatCmd::Files(files) => {
                let title = self.channels.get(&channel).map(|c| self.title(c)).unwrap_or_default();
                if confirm(&tr::confirm_send_files(files.len(), title), tr::send()) {
                    self.send_files(&channel, files, None);
                }
            }
            ChatCmd::PasteImage(data, w, h, depth) => {
                if confirm(tr::confirm_paste(), tr::send()) {
                    match images::save_png(&data, w, h, depth) {
                        Ok(path) => self.send_files(&channel, vec![path.clone()], Some(path)),
                        Err(e) => alert(&tr::paste_failed(e)),
                    }
                }
            }
            ChatCmd::Emoji => match self.chats.get_mut(&channel).filter(|c| c.picking() && c.react.is_none()) {
                Some(c) => c.close_picker(),
                None => self.open_picker(&channel, None),
            },
            ChatCmd::Pick(pick) => self.pick(channel, pick),
            ChatCmd::Suggest => {
                let Some(chat) = self.chats.get_mut(&channel) else { return };
                let mut found: Vec<(usize, &Asset)> = match chat.emote_query() {
                    Some(name) => {
                        let all = self.emotes.values().flatten();
                        all.filter_map(|e| Some((e.name.to_lowercase().find(&name)?, e))).collect()
                    }
                    None => Vec::new(),
                };
                // First those that start with the typed text.
                found.sort_by_key(|(at, e)| (*at > 0, e.name.to_lowercase()));
                chat.suggest(found.into_iter().take(suggest::LIMIT).map(|(_, e)| e.clone()).collect());
            }
            ChatCmd::Complete(name) => {
                if let Some(c) = self.chats.get_mut(&channel) {
                    c.complete(&name);
                }
            }
            ChatCmd::Typed => {
                let Some(c) = self.chats.get_mut(&channel) else { return };
                if c.typing_sent.is_none_or(|t| t.elapsed() > Duration::from_secs(8)) {
                    c.typing_sent = Some(Instant::now());
                    if let Some(api) = self.api.clone() {
                        spawn(self.tx, move |_| {
                            let _ = api.typing(&channel);
                            None
                        });
                    }
                }
            }
            ChatCmd::CancelReply => {
                if let Some(c) = self.chats.get_mut(&channel) {
                    if !c.cancel_edit() {
                        c.reply = None;
                    }
                }
                self.chat_status(&channel);
            }
            ChatCmd::GroupMenu => self.group_menu(channel),
            ChatCmd::View(action) => self.view_action(channel, action),
        }
    }

    fn open_picker(&mut self, channel: &str, react: Option<String>) {
        let all = |map: &BTreeMap<String, Vec<Asset>>| map.values().flatten().cloned().collect();
        let (emotes, stickers) = (all(&self.emotes), all(&self.stickers));
        if let Some(c) = self.chats.get_mut(channel) {
            c.open_picker(emotes, stickers, react);
        }
    }

    /// Emoji, emote or sticker picked from the conversation's list.
    fn pick(&mut self, channel: String, pick: Pick) {
        let Some(chat) = self.chats.get_mut(&channel) else { return };
        if let Some(message) = chat.react.take() {
            chat.close_picker();
            let emoji = match pick {
                Pick::Emoji(text) => text.to_string(),
                Pick::Emote(a) | Pick::Sticker(a) => format!("{}:{}", a.name, a.id),
            };
            if let Some(api) = self.api.clone() {
                spawn(self.tx, move |_| alert_on_error(api.react(&channel, &message, &emoji, true)));
            }
            return;
        }
        match pick {
            Pick::Emoji(text) => chat.insert(text),
            Pick::Emote(a) => chat.insert(&format!(":{}: ", a.name)),
            Pick::Sticker(a) => {
                chat.close_picker();
                let reply = chat.reply.take().map(|(id, _)| id);
                self.chat_status(&channel);
                if let Some(api) = self.api.clone() {
                    spawn(self.tx, move |_| {
                        alert_on_error(api.send_message(&channel, "", reply.as_deref(), Vec::new(), Some(&a.id)))
                    });
                }
            }
        }
    }

    /// Typed text with emote `:name:`s in the form the server expects.
    fn with_emotes(&self, text: &str) -> String {
        replace_emotes(text, |name| {
            let emote = self.emotes.values().flatten().find(|e| e.name == name)?;
            Some(format!("<{}:{name}:{}>", if emote.animated { "a" } else { "" }, emote.id))
        })
    }

    fn send_text(&mut self, channel: &str) {
        let Some(api) = self.api.clone() else { return };
        let Some(chat) = self.chats.get_mut(channel) else { return };
        let text = chat.input.value().trim().to_string();
        if text.is_empty() {
            return;
        }
        if text.chars().count() > api.instance.max_message_length {
            alert(&tr::message_too_long(api.instance.max_message_length));
            return;
        }
        if chat.editing.is_some() {
            self.send_edit(channel, text);
            return;
        }
        chat.input.set_value("");
        chat.typing_sent = None;
        chat.close_picker();
        chat.suggest(Vec::new());
        let reply = chat.reply.take().map(|(id, _)| id);
        let channel = channel.to_string();
        self.chat_status(&channel);
        let content = self.with_emotes(&text);
        spawn(self.tx, move |_| {
            api.send_message(&channel, &content, reply.as_deref(), Vec::new(), None)
                .err()
                .map(|e| Msg::SendFailed {
                    channel,
                    text,
                    error: e.to_string(),
                })
        });
    }

    fn send_edit(&mut self, channel: &str, text: String) {
        let Some(api) = self.api.clone() else { return };
        let Some(chat) = self.chats.get_mut(channel) else { return };
        let Some(message) = chat.editing.as_ref().map(|(id, _)| id.clone()) else { return };
        let before = chat.view.describe(&message).map(|(_, msg, _)| msg.text().trim().to_string());
        chat.cancel_edit();
        chat.close_picker();
        let channel = channel.to_string();
        self.chat_status(&channel);
        if before.as_ref() == Some(&text) {
            return;
        }
        let content = self.with_emotes(&text);
        spawn(self.tx, move |_| {
            api.edit_message(&channel, &message, &content)
                .err()
                .map(|e| Msg::EditFailed { channel, message, text, error: e.to_string() })
        });
    }

    /// Sends the files along with the typed text. `temporary` is deleted at the end.
    fn send_files(&mut self, channel: &str, files: Vec<PathBuf>, temporary: Option<PathBuf>) {
        let Some(api) = self.api.clone() else { return };
        let Some(chat) = self.chats.get_mut(channel) else { return };
        if files.len() > 10 {
            alert(tr::too_many_files());
            return;
        }
        if !chat.activity.is_empty() {
            alert(tr::upload_busy());
            return;
        }
        // The text being edited must not go out with the files.
        chat.cancel_edit();
        let text = chat.input.value().trim().to_string();
        chat.input.set_value("");
        let reply = chat.reply.take().map(|(id, _)| id);
        chat.activity = tr::preparing_upload().into();
        let channel = channel.to_string();
        self.chat_status(&channel);
        let content = self.with_emotes(&text);
        spawn(self.tx, move |tx| {
            let result = (|| {
                let mut attachments = Vec::new();
                for (i, path) in files.iter().enumerate() {
                    let progress = |sent: u64, total: u64| {
                        let percent = sent * 100 / total.max(1);
                        tx.send(Msg::Activity(
                            channel.clone(),
                            tr::upload_progress(i + 1, files.len(), percent),
                        ));
                    };
                    attachments.push(api.upload(&channel, path, i, &progress)?);
                }
                api.send_message(&channel, &content, reply.as_deref(), attachments, None)
            })();
            if let Some(t) = temporary {
                let _ = std::fs::remove_file(t);
            }
            Some(match result {
                Ok(_) => Msg::Activity(channel, String::new()),
                Err(e) => Msg::SendFailed {
                    channel,
                    text,
                    error: e.to_string(),
                },
            })
        });
    }

    fn close_viewer(&mut self) {
        if let Some(v) = self.viewer.take() {
            v.close();
        }
    }

    fn view_media(&mut self, channel: &str, a: &Attachment) {
        self.close_viewer();
        let Some(chat) = self.chats.get(channel) else { return };
        let viewer = Viewer::new(channel, a, &chat.win, self.tx);
        let source = viewer.source.clone();
        let video = viewer.video.is_some();
        self.viewer = Some(viewer);
        if !video {
            self.images.request(source);
            return;
        }
        let (Some(api), Some(url)) = (self.api.clone(), a.source()) else { return };
        let (file, size) = (source, a.size.max(1));
        spawn(self.tx, move |tx| {
            let progress = |n: u64| tx.send(Msg::Video(file.clone(), Download::Progress((n * 100 / size).min(100))));
            let state = match api.download(&url, file.as_ref(), &progress) {
                Ok(()) => Download::Done,
                Err(e) => Download::Failed(e.to_string()),
            };
            Some(Msg::Video(file.clone(), state))
        });
    }

    fn download(&mut self, channel: String, a: Attachment) {
        let Some(api) = self.api.clone() else { return };
        let Some(url) = a.source() else { return };
        let mut chooser = dialog::NativeFileChooser::new(dialog::NativeFileChooserType::BrowseSaveFile);
        chooser.set_title(tr::save_file_title());
        chooser.set_option(dialog::NativeFileChooserOptions::SaveAsConfirm);
        chooser.set_preset_file(&safe_filename(&a.filename));
        chooser.show();
        let dest = chooser.filename();
        if dest.as_os_str().is_empty() {
            return;
        }
        spawn(self.tx, move |tx| {
            let name = safe_filename(&a.filename);
            let progress = |n: u64| {
                let percent = (n * 100 / a.size.max(1)).min(100);
                tx.send(Msg::Activity(channel.clone(), tr::download_progress(&name, percent)));
            };
            progress(0);
            let result = api.download(&url, &dest, &progress);
            tx.send(Msg::Activity(channel.clone(), String::new()));
            alert_on_error(result)
        });
    }

    fn view_action(&mut self, channel: String, action: Action) {
        match action {
            Action::LoadOlder => {
                let Some(c) = self.chats.get_mut(&channel) else { return };
                if !c.view.is_loading() {
                    if let Some(oldest) = c.view.oldest_id() {
                        c.view.set_loading(true);
                        self.load_history(&channel, Some(oldest));
                    }
                }
            }
            Action::NeedImage(url) => self.images.request(url),
            Action::OpenLink(url) => {
                if confirm(&tr::confirm_link(&url), tr::open()) {
                    win::open_link(&url);
                }
            }
            Action::Download(a) => self.download(channel, a),
            Action::OpenMedia(a) => self.view_media(&channel, &a),
            Action::Reveal(message) => {
                if let Some(c) = self.chats.get_mut(&channel) {
                    c.view.reveal(message);
                }
            }
            Action::ToggleReaction(message, emoji, add) => {
                if let Some(api) = self.api.clone() {
                    spawn(self.tx, move |_| {
                        alert_on_error(api.react(&channel, &message, &emoji.api_key(), add))
                    });
                }
            }
            Action::Menu(message) => self.message_menu(channel, message),
            Action::Jump(message) => {
                self.seeking.insert(channel.clone(), (message, 10));
                self.seek(&channel);
            }
        }
    }

    fn message_menu(&mut self, channel: String, message: String) {
        #[derive(Clone, Copy)]
        enum Choice {
            Reply,
            React,
            Edit,
            Pin,
            CopyText,
            CopyLink,
            CopyId,
            Unread,
            Delete,
        }
        let Some(chat) = self.chats.get(&channel) else { return };
        let Some((author, msg, mine)) = chat.view.describe(&message) else { return };
        // Only regular messages and replies can be edited or pinned.
        let regular = matches!(msg.kind, 0 | 19);
        let link = self.message_link(&channel, &message);
        let mut choices = vec![
            (Choice::Reply, Item::new(tr::reply(), Icon::Reply)),
            (Choice::React, Item::new(tr::react(), Icon::Smile)),
        ];
        if mine && regular {
            choices.push((Choice::Edit, Item::new(tr::edit(), Icon::Edit)));
        }
        // Whether the user may pin in a server channel is up to the server.
        if regular {
            let label = if msg.pinned { tr::unpin() } else { tr::pin() };
            choices.push((Choice::Pin, Item::new(label, Icon::Pin)));
        }
        choices.push((Choice::Unread, Item::new(tr::mark_unread(), Icon::Unread)));
        choices.push((Choice::CopyText, Item::new(tr::copy_text(), Icon::Copy).separated()));
        if link.is_some() {
            choices.push((Choice::CopyLink, Item::new(tr::copy_link(), Icon::Link)));
        }
        choices.push((Choice::CopyId, Item::new(tr::copy_id(), Icon::Id)));
        if mine {
            choices.push((Choice::Delete, Item::new(tr::delete(), Icon::Trash).danger().separated()));
        }
        let (choices, items): (Vec<Choice>, Vec<Item>) = choices.into_iter().unzip();
        let Some(chosen) = menu::popup(&items) else { return };
        match choices[chosen] {
            Choice::Reply => {
                if let Some(c) = self.chats.get_mut(&channel) {
                    c.cancel_edit();
                    c.reply = Some((message, author));
                    let _ = c.input.take_focus();
                }
                self.chat_status(&channel);
            }
            Choice::React => self.open_picker(&channel, Some(message)),
            Choice::Edit => {
                if let Some(c) = self.chats.get_mut(&channel) {
                    c.edit(message, msg.text());
                }
                self.chat_status(&channel);
            }
            Choice::Pin => {
                if let Some(api) = self.api.clone() {
                    let pin = !msg.pinned;
                    spawn(self.tx, move |_| alert_on_error(api.pin(&channel, &message, pin)));
                }
            }
            Choice::CopyText => app::copy(&self.readable(&msg, false)),
            Choice::CopyLink => app::copy(&link.unwrap_or_default()),
            Choice::CopyId => app::copy(&message),
            Choice::Unread => self.mark_unread(channel, &message),
            Choice::Delete => {
                if confirm(tr::confirm_delete(), tr::delete()) {
                    if let Some(api) = self.api.clone() {
                        spawn(self.tx, move |_| alert_on_error(api.delete_message(&channel, &message)));
                    }
                }
            }
        }
    }

    /// Address of a message in the web app, in the same form it uses.
    fn message_link(&self, channel: &str, message: &str) -> Option<String> {
        let base = &self.api.as_ref()?.instance.webapp;
        let guild = self.channels.get(channel)?.guild_id.as_deref().unwrap_or("@me");
        (!base.is_empty()).then(|| format!("{base}/channels/{guild}/{channel}/{message}"))
    }

    fn mark_unread(&mut self, channel: String, message: &str) {
        let Some(api) = self.api.clone() else { return };
        let Some(chat) = self.chats.get(&channel) else { return };
        let (previous, others) = chat.view.unread_from(message);
        let marker = previous.unwrap_or_else(|| snowflake(message).saturating_sub(1).to_string());
        // As when reading: in server channels only mentions are counted.
        let count = if self.channels.get(&channel).is_some_and(Channel::is_text) { 0 } else { others };
        self.held.insert(channel.clone());
        self.read.insert(channel.clone(), snowflake(&marker));
        if count > 0 {
            self.unread.insert(channel.clone(), count);
        }
        self.roster_dirty = true;
        spawn(self.tx, move |_| alert_on_error(api.mark_unread(&channel, &marker, count)));
    }

    fn group_menu(&mut self, channel: String) {
        let Some(api) = self.api.clone() else { return };
        let Some(c) = self.channels.get(&channel) else { return };
        let recipients = c.recipients.clone();
        let current = c.name.clone();
        let items = [
            Item::new(tr::view_members(), Icon::Users),
            Item::new(tr::add_people(), Icon::UserPlus),
            Item::new(tr::rename_group(), Icon::Edit),
            Item::new(tr::leave_group(), Icon::Exit).danger().separated(),
        ];
        match menu::popup(&items) {
            Some(0) => {
                let mut names: Vec<String> = recipients.iter().map(|r| self.user_name(r)).collect();
                if !recipients.contains(&self.me.id) {
                    names.push(tr::you(self.me.name()));
                }
                alert(&names.join("\n"));
            }
            Some(1) => {
                let people = self.candidates(&recipients);
                if let Some(chosen) = dialogs::pick_users(tr::add_to_group(), &people) {
                    spawn(self.tx, move |_| {
                        alert_on_error(
                            chosen
                                .iter()
                                .try_for_each(|u| api.add_recipient(&channel, u).map(drop)),
                        )
                    });
                }
            }
            Some(2) => {
                if let Some(name) = dialogs::prompt(tr::group_name(), &current) {
                    let name = name.trim().to_string();
                    if !name.is_empty() {
                        spawn(self.tx, move |_| alert_on_error(api.rename_group(&channel, &name)));
                    }
                }
            }
            Some(3) => {
                if confirm(tr::confirm_leave_group(), tr::leave()) {
                    let me = self.me.id.clone();
                    spawn(self.tx, move |_| alert_on_error(api.remove_recipient(&channel, &me)));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::replace_emotes;

    #[test]
    fn emote_names_become_codes() {
        let find = |name: &str| (name == "oi").then(|| "<:oi:7>".to_string());
        assert_eq!(replace_emotes("às 10:30 :oi::oi: :nada: :oi", find), "às 10:30 <:oi:7><:oi:7> :nada: :oi");
        assert_eq!(replace_emotes("<:oi:7>", find), "<:oi:7>");
    }
}
