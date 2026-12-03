//! Fluxer HTTP client. Every call is blocking and runs off the UI
//! thread.

use crate::i18n as tr;
use crate::captcha;
use crate::model::{self, Message};
use serde_json::{json, Value};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub const USER_AGENT: &str = concat!("fluxer-lite/", env!("CARGO_PKG_VERSION"));

#[derive(Clone, Debug)]
pub struct Instance {
    pub api: String,
    pub gateway: String,
    /// Server for profile pictures.
    pub media: String,
    /// Address of the web app, for message links; may be empty.
    pub webapp: String,
    pub max_message_length: usize,
    pub max_file_size: u64,
}

#[derive(Debug)]
pub struct ApiError {
    pub message: String,
}

impl ApiError {
    fn local(message: impl ToString) -> Self {
        ApiError {
            message: message.to_string(),
        }
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

pub type Result<T> = std::result::Result<T, ApiError>;

pub enum LoginResult {
    Token(String),
    Totp(String),
}

pub struct Api {
    agent: ureq::Agent,
    pub instance: Instance,
    pub token: String,
}

fn new_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(90))
        .timeout_write(Duration::from_secs(90))
        .max_idle_connections_per_host(2)
        .user_agent(USER_AGENT)
        .build()
}

fn read_error(status: u16, body: &Value) -> ApiError {
    let mut message = model::str_of(body, "message");
    let details: Vec<String> = model::array(body, "errors")
        .iter()
        .filter_map(|e| model::opt_str(e, "message"))
        .collect();
    if !details.is_empty() {
        message = details.join("\n");
    }
    if message.is_empty() {
        message = tr::http_error(status);
    }
    ApiError { message }
}

fn read_json(resp: ureq::Response) -> Result<Value> {
    if resp.status() == 204 {
        return Ok(Value::Null);
    }
    let mut text = String::new();
    resp.into_reader()
        .take(32 * 1024 * 1024)
        .read_to_string(&mut text)
        .map_err(ApiError::local)?;
    if text.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(ApiError::local)
}

fn encode_segment(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b':' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn discover(server: &str) -> Result<Instance> {
    let mut base = server.trim().trim_end_matches('/').to_string();
    if !base.contains("://") {
        base = format!("https://{base}");
    }
    // Password and token travel here: only encrypted connections are accepted.
    if !base.starts_with("https://") {
        return Err(ApiError::local(tr::needs_https()));
    }
    let resp = new_agent()
        .get(&format!("{base}/.well-known/fluxer"))
        .call()
        .map_err(|e| ApiError::local(tr::server_unavailable(e)))?;
    let v = read_json(resp)?;
    let endpoints = &v["endpoints"];
    let api = model::opt_str(endpoints, "api_client")
        .or_else(|| model::opt_str(endpoints, "api"))
        .ok_or_else(|| ApiError::local(tr::not_fluxer()))?;
    let gateway = model::opt_str(endpoints, "gateway")
        .ok_or_else(|| ApiError::local(tr::no_gateway()))?;
    if !api.starts_with("https://") || !gateway.starts_with("wss://") {
        return Err(ApiError::local(tr::insecure_server()));
    }
    let limits = &v["limits"]["rules"][0]["overrides"];
    Ok(Instance {
        api,
        gateway,
        media: model::str_of(endpoints, "media"),
        webapp: model::str_of(endpoints, "webapp").trim_end_matches('/').to_string(),
        max_message_length: limits["max_message_length"].as_u64().unwrap_or(2000) as usize,
        max_file_size: limits["max_attachment_file_size"]
            .as_u64()
            .unwrap_or(25 * 1024 * 1024),
    })
}

impl Api {
    pub fn new(instance: Instance, token: String) -> Arc<Self> {
        Arc::new(Api {
            agent: new_agent(),
            instance,
            token,
        })
    }

    /// Makes an API request, solving captchas and waiting out rate limits.
    pub fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value> {
        let url = format!("{}/v1{}", self.instance.api, path);
        let mut captcha_token: Option<String> = None;
        let mut attempts = 0;
        loop {
            attempts += 1;
            let mut req = self.agent.request(method, &url);
            if !self.token.is_empty() {
                req = req.set("Authorization", &self.token);
            }
            if let Some(t) = &captcha_token {
                req = req.set("X-Captcha-Token", t);
            }
            let result = match body {
                Some(b) => req.send_json(b),
                None => req.call(),
            };
            match result {
                Ok(resp) => return read_json(resp),
                Err(ureq::Error::Status(status, resp)) => {
                    let retry_after = resp
                        .header("Retry-After")
                        .and_then(|h| h.parse::<f64>().ok());
                    let v = read_json(resp).unwrap_or(Value::Null);
                    let err = read_error(status, &v);
                    if attempts < 4 && v.get("altcha_challenge").is_some() {
                        captcha_token =
                            Some(captcha::solve(&v["altcha_challenge"]).map_err(ApiError::local)?);
                        continue;
                    }
                    if status == 429 && attempts < 4 {
                        let wait = v["retry_after"].as_f64().or(retry_after).unwrap_or(2.0);
                        if wait <= 15.0 {
                            std::thread::sleep(Duration::from_secs_f64(wait.max(0.5)));
                            continue;
                        }
                    }
                    return Err(err);
                }
                Err(e) => return Err(ApiError::local(tr::network_failure(e))),
            }
        }
    }

    pub fn login(&self, user: &str, password: &str) -> Result<LoginResult> {
        let v = self.request(
            "POST",
            "/auth/login",
            Some(&json!({ "login": user, "password": password })),
        )?;
        if let Some(token) = model::opt_str(&v, "token") {
            return Ok(LoginResult::Token(token));
        }
        if v["mfa"].as_bool() == Some(true) {
            if v["totp"].as_bool() == Some(false) && v["backup_codes"].as_bool() != Some(true) {
                return Err(ApiError::local(
                    tr::passkey_only(),
                ));
            }
            return Ok(LoginResult::Totp(model::str_of(&v, "ticket")));
        }
        Err(ApiError::local(tr::bad_login_reply()))
    }

    pub fn login_totp(&self, ticket: &str, code: &str) -> Result<String> {
        let v = self.request(
            "POST",
            "/auth/login/mfa/totp",
            Some(&json!({ "ticket": ticket, "code": code })),
        )?;
        model::opt_str(&v, "token").ok_or_else(|| ApiError::local(tr::code_refused()))
    }

    pub fn logout(&self) -> Result<Value> {
        self.request("POST", "/auth/logout", Some(&json!({})))
    }

    pub fn messages(&self, channel: &str, before: Option<&str>) -> Result<Vec<Message>> {
        let mut path = format!("/channels/{channel}/messages?limit=50");
        if let Some(b) = before {
            path.push_str("&before=");
            path.push_str(b);
        }
        let v = self.request("GET", &path, None)?;
        let mut list: Vec<Message> = serde_json::from_value(v).map_err(ApiError::local)?;
        list.reverse();
        Ok(list)
    }

    pub fn send_message(
        &self,
        channel: &str,
        content: &str,
        reply_to: Option<&str>,
        attachments: Vec<Value>,
        sticker: Option<&str>,
    ) -> Result<Value> {
        let mut body = json!({ "content": content });
        if let Some(id) = sticker {
            body["sticker_ids"] = json!([id]);
        }
        if let Some(id) = reply_to {
            body["message_reference"] = json!({ "message_id": id });
        }
        if !attachments.is_empty() {
            body["attachments"] = Value::Array(attachments);
        }
        self.request("POST", &format!("/channels/{channel}/messages"), Some(&body))
    }

    pub fn delete_message(&self, channel: &str, message: &str) -> Result<Value> {
        self.request(
            "DELETE",
            &format!("/channels/{channel}/messages/{message}"),
            None,
        )
    }

    pub fn ack(&self, channel: &str, message: &str) -> Result<Value> {
        self.request(
            "POST",
            &format!("/channels/{channel}/messages/{message}/ack"),
            Some(&json!({ "mention_count": 0 })),
        )
    }

    /// Moves the read marker back to `message`: what follows it becomes unread.
    pub fn mark_unread(&self, channel: &str, message: &str, count: u32) -> Result<Value> {
        self.request(
            "POST",
            &format!("/channels/{channel}/messages/{message}/ack"),
            Some(&json!({ "mention_count": count, "manual": true })),
        )
    }

    pub fn edit_message(&self, channel: &str, message: &str, content: &str) -> Result<Value> {
        self.request(
            "PATCH",
            &format!("/channels/{channel}/messages/{message}"),
            Some(&json!({ "content": content })),
        )
    }

    pub fn pin(&self, channel: &str, message: &str, pin: bool) -> Result<Value> {
        self.request(
            if pin { "PUT" } else { "DELETE" },
            &format!("/channels/{channel}/pins/{message}"),
            None,
        )
    }

    pub fn typing(&self, channel: &str) -> Result<Value> {
        self.request("POST", &format!("/channels/{channel}/typing"), Some(&json!({})))
    }

    pub fn react(&self, channel: &str, message: &str, emoji: &str, add: bool) -> Result<Value> {
        self.request(
            if add { "PUT" } else { "DELETE" },
            &format!(
                "/channels/{channel}/messages/{message}/reactions/{}/@me",
                encode_segment(emoji)
            ),
            None,
        )
    }

    pub fn open_dm(&self, user: &str) -> Result<Value> {
        self.request(
            "POST",
            "/users/@me/channels",
            Some(&json!({ "recipient_id": user })),
        )
    }

    pub fn create_group(&self, users: &[String]) -> Result<Value> {
        self.request(
            "POST",
            "/users/@me/channels",
            Some(&json!({ "recipients": users })),
        )
    }

    pub fn rename_group(&self, channel: &str, name: &str) -> Result<Value> {
        self.request(
            "PATCH",
            &format!("/channels/{channel}"),
            Some(&json!({ "type": 3, "name": name })),
        )
    }

    pub fn add_recipient(&self, channel: &str, user: &str) -> Result<Value> {
        self.request(
            "PUT",
            &format!("/channels/{channel}/recipients/{user}"),
            Some(&json!({})),
        )
    }

    pub fn remove_recipient(&self, channel: &str, user: &str) -> Result<Value> {
        self.request(
            "DELETE",
            &format!("/channels/{channel}/recipients/{user}"),
            None,
        )
    }

    /// Sends a friend request (POST) or accepts a received one (PUT).
    pub fn friend(&self, user: &str, accept: bool) -> Result<Value> {
        self.request(
            if accept { "PUT" } else { "POST" },
            &format!("/users/@me/relationships/{user}"),
            Some(&json!({})),
        )
    }

    /// Sends the file straight to storage and returns the attachment object to
    /// use in `send_message`. The file is read in chunks, never loaded whole.
    pub fn upload(
        &self,
        channel: &str,
        path: &Path,
        index: usize,
        progress: &dyn Fn(u64, u64),
    ) -> Result<Value> {
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(tr::file())
            .to_string();
        let mut file = File::open(path).map_err(|e| ApiError::local(format!("{filename}: {e}")))?;
        let size = file.metadata().map_err(ApiError::local)?.len();
        if size > self.instance.max_file_size {
            return Err(ApiError::local(tr::file_too_big(&filename)));
        }
        let content_type = content_type_of(&filename);
        let plan = self.request(
            "POST",
            &format!("/channels/{channel}/attachments"),
            Some(&json!({ "attachments": [{
                "id": index, "filename": filename,
                "file_size": size, "content_type": content_type,
            }]})),
        )?;
        let entry = &plan["attachments"][0];
        let key = model::opt_str(entry, "upload_filename")
            .ok_or_else(|| ApiError::local(tr::upload_denied()))?;
        let content_type =
            model::opt_str(entry, "content_type").unwrap_or_else(|| content_type.to_string());

        progress(0, size);
        if let Some(url) = model::opt_str(entry, "upload_url") {
            self.put(&url, Some(&content_type), &mut file, size)?;
            progress(size, size);
        } else {
            let part_size = entry["part_size"].as_u64().filter(|&n| n > 0);
            let part_size = part_size.ok_or_else(|| ApiError::local(tr::bad_upload_plan()))?;
            let mut sent = 0;
            for part in model::array(entry, "parts") {
                let url = model::str_of(part, "upload_url");
                let len = part_size.min(size - sent);
                self.put(&url, None, &mut file, len)?;
                sent += len;
                progress(sent, size);
            }
            self.request(
                "POST",
                &format!("/channels/{channel}/attachments/complete"),
                Some(&json!({ "uploads": [{
                    "upload_filename": key, "upload_id": entry["upload_id"],
                }]})),
            )?;
        }
        Ok(json!({
            "id": index, "filename": filename, "upload_filename": key,
            "file_size": size, "content_type": content_type,
        }))
    }

    fn put(&self, url: &str, content_type: Option<&str>, file: &mut File, len: u64) -> Result<()> {
        if !url.starts_with("https://") {
            return Err(ApiError::local(tr::insecure_upload()));
        }
        let mut req = self.agent.put(url).set("Content-Length", &len.to_string());
        if let Some(ct) = content_type {
            req = req.set("Content-Type", ct);
        }
        match req.send(Read::take(&mut *file, len)) {
            Ok(_) => Ok(()),
            Err(ureq::Error::Status(s, _)) => {
                Err(ApiError::local(tr::upload_refused(s)))
            }
            Err(e) => Err(ApiError::local(tr::upload_failed(e))),
        }
    }

    fn get_media(&self, url: &str) -> Result<ureq::Response> {
        if !url.starts_with("https://") {
            return Err(ApiError::local(tr::insecure_file()));
        }
        let mut req = self.agent.get(url);
        // The token only goes with URLs of the API itself, never third parties.
        if url.starts_with(&format!("{}/", self.instance.api)) {
            req = req.set("Authorization", &self.token);
        }
        req.call()
            .map_err(|e| ApiError::local(tr::download_failed(e)))
    }

    pub fn fetch_bytes(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        self.get_media(url)?
            .into_reader()
            .take(limit)
            .read_to_end(&mut data)
            .map_err(ApiError::local)?;
        Ok(data)
    }

    /// Downloads to a temporary file and only renames it when finished.
    pub fn download(&self, url: &str, dest: &Path, progress: &dyn Fn(u64)) -> Result<()> {
        let mut reader = self.get_media(url)?.into_reader();
        let mut partial = dest.as_os_str().to_owned();
        partial.push(".part");
        let mut out = File::create(&partial).map_err(ApiError::local)?;
        let mut buf = vec![0u8; 64 * 1024];
        let mut total = 0u64;
        let mut reported = 0u64;
        loop {
            let n = match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) => {
                    drop(out);
                    let _ = std::fs::remove_file(&partial);
                    return Err(ApiError::local(e));
                }
            };
            out.write_all(&buf[..n]).map_err(ApiError::local)?;
            total += n as u64;
            if total - reported > 512 * 1024 {
                reported = total;
                progress(total);
            }
        }
        drop(out);
        std::fs::rename(&partial, dest).map_err(ApiError::local)
    }
}

fn content_type_of(filename: &str) -> &'static str {
    let ext = filename.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "txt" => "text/plain",
        _ => "application/octet-stream",
    }
}
