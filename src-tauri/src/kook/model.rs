use serde_json::Value;

pub use crate::platform::types::{
    Asset, Channel, ChannelKind, ChannelUnread, DmChat, DmPage, DmSent, DmUser, GuildAccess,
    History, LiveInfo, Member, MemberPage, MessageLocation, Overwrite, Page, Role, RoleKind,
    UserOverwrite, VoiceUser,
};

mod channel;
mod dm;
mod guild;
mod message;
#[cfg(test)]
mod tests;

pub use self::channel::{flatten_view_channels, merge_channels};
pub use self::message::parse_unread;

#[must_use]
pub fn id_str(v: Option<&Value>) -> Option<String> {
    id_of(v)
}

#[must_use]
pub fn is_mobile_os(os: &str) -> bool {
    matches!(
        os.trim().to_ascii_lowercase().as_str(),
        "ios" | "android" | "mobile" | "iphone" | "ipad"
    )
}

pub(super) fn id_of(v: Option<&Value>) -> Option<String> {
    let s = match v? {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    (!s.is_empty() && s != "0").then_some(s)
}

pub(super) fn int_of(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.parse().ok(),
        Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

pub(super) fn bits_of(v: Option<&Value>) -> u64 {
    int_of(v).and_then(|n| u64::try_from(n).ok()).unwrap_or(0)
}

pub(super) fn kind_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}
