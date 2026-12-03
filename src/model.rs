//! Fluxer API types, read leniently from JSON.

use serde::Deserialize;
use serde_json::Value;

pub const CHANNEL_TEXT: i64 = 0;
pub const CHANNEL_DM: i64 = 1;
pub const CHANNEL_GROUP: i64 = 3;
pub const CHANNEL_NEWS: i64 = 5;

pub const REL_FRIEND: i64 = 1;
pub const REL_INCOMING: i64 = 3;
pub const REL_OUTGOING: i64 = 4;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct User {
    pub id: String,
    pub username: String,
    pub global_name: Option<String>,
    /// Profile picture identifier.
    pub avatar: Option<String>,
}

impl User {
    pub fn name(&self) -> &str {
        match &self.global_name {
            Some(n) if !n.is_empty() => n,
            _ if !self.username.is_empty() => &self.username,
            _ => &self.id,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Channel {
    pub id: String,
    pub kind: i64,
    pub name: String,
    pub guild_id: Option<String>,
    /// Channel category.
    pub parent_id: Option<String>,
    pub position: i64,
    pub recipients: Vec<String>,
    pub last_message_id: Option<String>,
}

impl Channel {
    /// Server channel with messages: text or announcements.
    pub fn is_text(&self) -> bool {
        matches!(self.kind, CHANNEL_TEXT | CHANNEL_NEWS)
    }
}

pub struct Role {
    pub name: String,
    /// Whether it shows as a separate group in the member list.
    pub hoist: bool,
    /// Order in the member list.
    pub position: i64,
    /// Order in the role hierarchy, which decides the name color.
    pub rank: i64,
    /// RGB; 0 means no color.
    pub color: u32,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Attachment {
    pub id: String,
    pub filename: String,
    pub size: u64,
    pub url: Option<String>,
    pub proxy_url: Option<String>,
    pub content_type: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

impl Attachment {
    pub fn is_image(&self) -> bool {
        matches!(
            self.content_type.as_deref(),
            Some("image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/bmp")
        ) && self.width.unwrap_or(0) > 0
    }

    pub fn is_video(&self) -> bool {
        self.content_type.as_deref().is_some_and(|t| t.starts_with("video/"))
    }

    /// Width and height; videos may come without them.
    pub fn dimensions(&self) -> (u32, u32) {
        match (self.width, self.height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => (w, h),
            _ => (1280, 720),
        }
    }

    /// Address of the original file.
    pub fn source(&self) -> Option<String> {
        self.url.clone().or_else(|| self.proxy_url.clone())
    }
}

/// Link preview; only image and GIF ones are used.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Embed {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: Option<String>,
    pub thumbnail: Option<Attachment>,
    pub image: Option<Attachment>,
}

/// Emote or sticker of a server.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Asset {
    pub id: String,
    pub name: String,
    pub animated: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ReactionEmoji {
    pub name: String,
    pub id: Option<String>,
}

impl ReactionEmoji {
    /// Value of the emoji in the path of the reaction routes.
    pub fn api_key(&self) -> String {
        match &self.id {
            Some(id) => format!("{}:{}", self.name, id),
            None => self.name.clone(),
        }
    }

    pub fn same(&self, other: &ReactionEmoji) -> bool {
        match (&self.id, &other.id) {
            (Some(a), Some(b)) => a == b,
            (None, None) => self.name == other.name,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Reaction {
    pub emoji: ReactionEmoji,
    pub count: i64,
    pub me: Option<bool>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Message {
    pub id: String,
    pub channel_id: String,
    /// Regular message or system notice.
    #[serde(rename = "type")]
    pub kind: i64,
    pub author: User,
    pub content: Option<String>,
    pub timestamp: String,
    pub edited_timestamp: Option<String>,
    pub pinned: bool,
    pub attachments: Option<Vec<Attachment>>,
    pub embeds: Option<Vec<Embed>>,
    pub stickers: Option<Vec<Asset>>,
    pub reactions: Option<Vec<Reaction>>,
    pub mentions: Option<Vec<User>>,
    pub referenced_message: Option<Box<Message>>,
}

impl Message {
    pub fn text(&self) -> &str {
        self.content.as_deref().unwrap_or("")
    }

    pub fn attachments(&self) -> &[Attachment] {
        self.attachments.as_deref().unwrap_or(&[])
    }

    pub fn reactions(&self) -> &[Reaction] {
        self.reactions.as_deref().unwrap_or(&[])
    }
}

pub fn str_of(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

pub fn opt_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

pub fn array<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

pub fn parse_user(v: &Value) -> Option<User> {
    let u = User::deserialize(v).ok()?;
    (!u.id.is_empty()).then_some(u)
}

/// Reads a channel. Recipients may come as user objects or just as ids.
pub fn parse_channel(v: &Value) -> Option<Channel> {
    let id = opt_str(v, "id")?;
    let mut recipients: Vec<String> = array(v, "recipients")
        .iter()
        .filter_map(|r| r.as_str().map(str::to_string).or_else(|| opt_str(r, "id")))
        .collect();
    if recipients.is_empty() {
        recipients = array(v, "recipient_ids")
            .iter()
            .filter_map(|r| r.as_str().map(str::to_string))
            .collect();
    }
    Some(Channel {
        id,
        kind: v.get("type").and_then(Value::as_i64).unwrap_or(0),
        name: str_of(v, "name"),
        guild_id: opt_str(v, "guild_id"),
        parent_id: opt_str(v, "parent_id"),
        position: v.get("position").and_then(Value::as_i64).unwrap_or(0),
        recipients,
        last_message_id: opt_str(v, "last_message_id"),
    })
}

/// Compares snowflakes (decimal integers as text).
pub fn snowflake(id: &str) -> u64 {
    id.parse().unwrap_or(0)
}

/// The smallest snowflake for an ISO 8601 time in UTC.
pub fn snowflake_at(iso: &str) -> Option<u64> {
    let num = |r: std::ops::Range<usize>| iso.get(r)?.parse::<u64>().ok();
    let (year, month, day) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let seconds = num(11..13)? * 3600 + num(14..16)? * 60 + num(17..19)?;
    // The year starts in March, so the leap day falls at the end.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year.checked_sub(1)?, month + 9) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day;
    // Days until 1/1/2015, where snowflake counting starts.
    Some((days.checked_sub(735_905)? * 86_400 + seconds) * 1000 << 22)
}

#[cfg(test)]
mod tests {
    use super::snowflake_at;

    #[test]
    fn snowflake_of_a_date() {
        assert_eq!(snowflake_at("2015-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(snowflake_at("2016-03-01T00:00:01Z"), Some((425 * 86_400 + 1) * 1000 << 22));
        assert_eq!(snowflake_at(""), None);
    }
}
