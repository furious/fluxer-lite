pub mod chat;
pub mod chatview;
pub mod dialogs;
pub mod frame;
pub mod login;
pub mod menu;
pub mod photos;
pub mod picker;
pub mod picture;
pub mod roster;
pub mod suggest;
pub mod theme;
pub mod video;
pub mod viewer;
pub mod widgets;

use crate::api::{Api, Instance, LoginResult};
use crate::gateway;
use crate::model::Message;
use serde_json::Value;
use std::sync::Arc;

pub enum Download {
    /// Percentage received.
    Progress(u64),
    Done,
    Failed(String),
}

/// Everything the UI and the network threads send to the main loop.
pub enum Msg {
    LoginSubmit,
    LoginDone(Result<(Instance, LoginResult), String>),
    /// Session ready to connect (sign-in finished or saved token).
    Connect(Result<Arc<Api>, String>),
    Gateway(u64, gateway::Event),
    /// Click on one's own name: status and signing out.
    Profile,
    ToggleTheme,
    Settings,
    NewGroup,
    /// The main window was closed.
    CloseMain,
    ShowMain,
    Quit,
    RosterChanged,
    RosterOpen(roster::Row),
    RosterMenu(roster::Row),
    Chat(String, chat::ChatCmd),
    History {
        channel: String,
        older: bool,
        result: Result<Vec<Message>, String>,
    },
    /// Channel created or opened: show the window.
    OpenChannel(Result<Value, String>),
    Image(String, Option<Vec<u8>>),
    /// Time for the next frame of animated images.
    Animate,
    CloseViewer,
    /// Download of a video to this temporary file.
    Video(String, Download),
    /// Upload/download progress shown in the conversation bar.
    Activity(String, String),
    SendFailed {
        channel: String,
        text: String,
        error: String,
    },
    EditFailed {
        channel: String,
        message: String,
        text: String,
        error: String,
    },
    Alert(String),
    Tick,
}
