//! Real-time connection (WebSocket) to the Fluxer gateway, on its own thread,
//! with heartbeat, session resume and reconnection.

use crate::i18n as tr;
use serde_json::{json, Value};
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

pub enum Event {
    Dispatch(String, Value),
    Connected,
    Disconnected(String),
    /// The token is no longer valid: the user must sign in again.
    AuthFailed,
}

struct Session {
    id: String,
    seq: u64,
}

enum End {
    Retry(String),
    AuthFailed,
    Stop,
}

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

/// Starts the gateway thread. Closing the command channel ends the connection.
pub fn spawn(
    url: String,
    token: String,
    on_event: impl Fn(Event) + Send + 'static,
) -> Sender<Value> {
    let (tx, rx) = std::sync::mpsc::channel::<Value>();
    std::thread::spawn(move || {
        let mut session: Option<Session> = None;
        let mut backoff = 1;
        loop {
            let started = Instant::now();
            match run(&url, &token, &mut session, &rx, &on_event) {
                End::Stop => break,
                End::AuthFailed => {
                    on_event(Event::AuthFailed);
                    break;
                }
                End::Retry(why) => on_event(Event::Disconnected(why)),
            }
            if started.elapsed() > Duration::from_secs(60) {
                backoff = 1;
            }
            let until = Instant::now() + Duration::from_secs(backoff);
            while Instant::now() < until {
                // Pending commands are discarded; they are sent again after READY.
                if let Err(TryRecvError::Disconnected) = rx.try_recv() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            backoff = (backoff * 2).min(30);
        }
    });
    tx
}

fn connect(url: &str) -> Result<Socket, String> {
    let full = format!("{}?v=1&encoding=json", url.trim_end_matches('/'));
    let rest = url.split("://").nth(1).ok_or(tr::invalid_address())?;
    let authority = rest.split('/').next().unwrap_or(rest);
    let address = if authority.contains(':') {
        authority.to_string()
    } else {
        format!("{authority}:443")
    };
    let mut last = tr::address_not_found().to_string();
    for addr in address.to_socket_addrs().map_err(|e| e.to_string())? {
        match TcpStream::connect_timeout(&addr, Duration::from_secs(15)) {
            Ok(tcp) => {
                let timeout = Some(Duration::from_secs(20));
                tcp.set_read_timeout(timeout).map_err(|e| e.to_string())?;
                tcp.set_write_timeout(timeout).map_err(|e| e.to_string())?;
                let (socket, _) =
                    tungstenite::client_tls(full.as_str(), tcp).map_err(|e| e.to_string())?;
                // After the handshake, short reads allow alternating between
                // receiving, sending commands and the heartbeat.
                let short = Some(Duration::from_millis(250));
                match socket.get_ref() {
                    MaybeTlsStream::Plain(s) => s.set_read_timeout(short),
                    MaybeTlsStream::Rustls(s) => s.sock.set_read_timeout(short),
                    _ => Ok(()),
                }
                .map_err(|e| e.to_string())?;
                return Ok(socket);
            }
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

fn send(socket: &mut Socket, v: &Value) -> Result<(), End> {
    socket
        .send(Message::Text(v.to_string()))
        .map_err(|e| End::Retry(e.to_string()))
}

fn run(
    url: &str,
    token: &str,
    session: &mut Option<Session>,
    commands: &Receiver<Value>,
    on_event: &dyn Fn(Event),
) -> End {
    match pump(url, token, session, commands, on_event) {
        Ok(end) | Err(end) => end,
    }
}

fn pump(
    url: &str,
    token: &str,
    session: &mut Option<Session>,
    commands: &Receiver<Value>,
    on_event: &dyn Fn(Event),
) -> Result<End, End> {
    let mut socket = connect(url).map_err(End::Retry)?;
    let mut interval = Duration::from_secs(40);
    let mut next_beat: Option<Instant> = None;
    let mut waiting_ack = false;
    let mut ready = false;
    let opened = Instant::now();

    loop {
        if let Some(at) = next_beat {
            if Instant::now() >= at {
                if waiting_ack {
                    return Ok(End::Retry(tr::no_reply().into()));
                }
                let seq = session.as_ref().map(|s| s.seq);
                send(&mut socket, &json!({ "op": 1, "d": seq }))?;
                waiting_ack = true;
                next_beat = Some(Instant::now() + interval);
            }
        } else if opened.elapsed() > Duration::from_secs(30) {
            return Ok(End::Retry(tr::server_silent().into()));
        }

        loop {
            match commands.try_recv() {
                Ok(cmd) if ready => send(&mut socket, &cmd)?,
                Ok(_) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    let _ = socket.close(None);
                    return Ok(End::Stop);
                }
            }
        }

        let text = match socket.read() {
            Ok(Message::Text(t)) => t,
            Ok(Message::Close(frame)) => {
                let (code, reason) = frame
                    .map(|f| (u16::from(f.code), f.reason.into_owned()))
                    .unwrap_or((1000, String::new()));
                return Ok(match code {
                    4004 => End::AuthFailed,
                    4007 | 4009 => {
                        *session = None;
                        End::Retry(reason)
                    }
                    _ => End::Retry(tr::connection_closed(code, &reason)),
                });
            }
            Ok(_) => continue,
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                continue
            }
            Err(e) => return Ok(End::Retry(e.to_string())),
        };
        let mut v: Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(_) => continue,
        };
        match v["op"].as_i64() {
            Some(10) => {
                interval = Duration::from_millis(
                    v["d"]["heartbeat_interval"].as_u64().unwrap_or(40_000),
                );
                next_beat = Some(Instant::now() + interval / 2);
                let hello = match session {
                    Some(s) => json!({ "op": 6, "d": {
                        "token": token, "session_id": s.id, "seq": s.seq,
                    }}),
                    None => json!({ "op": 2, "d": {
                        "token": token,
                        "properties": {
                            "os": "Windows", "browser": "fluxer-lite", "device": "desktop",
                        },
                    }}),
                };
                send(&mut socket, &hello)?;
            }
            Some(11) => waiting_ack = false,
            Some(1) => {
                let seq = session.as_ref().map(|s| s.seq);
                send(&mut socket, &json!({ "op": 1, "d": seq }))?;
            }
            Some(7) => return Ok(End::Retry(tr::reconnect_requested().into())),
            Some(9) => {
                *session = None;
                return Ok(End::Retry(tr::gateway_expired().into()));
            }
            Some(0) => {
                let name = v["t"].as_str().unwrap_or("").to_string();
                let data = v["d"].take();
                if let (Some(s), Some(seq)) = (session.as_mut(), v["s"].as_u64()) {
                    s.seq = seq;
                }
                if name == "READY" {
                    *session = Some(Session {
                        id: data["session_id"].as_str().unwrap_or("").to_string(),
                        seq: v["s"].as_u64().unwrap_or(1),
                    });
                }
                if name == "READY" || name == "RESUMED" {
                    ready = true;
                    on_event(Event::Connected);
                }
                on_event(Event::Dispatch(name, data));
            }
            _ => {}
        }
    }
}
