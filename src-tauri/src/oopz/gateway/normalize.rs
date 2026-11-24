use serde_json::{Value, json};

use super::super::cache::{CachedMessage, OopzCache};
use super::protocol::{str_any, timestamp_to_ms};

fn attachment_summary(first_att: Option<&Value>, att_type: &str) -> Option<Value> {
    first_att.map(|a| {
        let url = str_any(a, &["url"]);
        let name = str_any(a, &["displayName", "name"]);
        let size = a.get("fileSize").and_then(Value::as_u64).unwrap_or(0);
        json!({
            "type": att_type.to_lowercase(),
            "url": url,
            "name": name,
            "size": size
        })
    })
}

fn is_image_marker_dims(dims: &str) -> bool {
    if dims.is_empty() {
        return true;
    }
    dims.strip_prefix('w')
        .and_then(|s| s.split_once('h'))
        .is_some_and(|(w, h)| {
            !w.is_empty()
                && !h.is_empty()
                && w.bytes().all(|b| b.is_ascii_digit())
                && h.bytes().all(|b| b.is_ascii_digit())
        })
}

fn has_oopz_image_marker(content: &str) -> bool {
    let mut rest = content.trim();
    if rest.is_empty() {
        return false;
    }
    while !rest.is_empty() {
        let Some(after_prefix) = rest.strip_prefix("![IMAGE") else {
            return false;
        };
        let Some((dims, after_open)) = after_prefix.split_once("](") else {
            return false;
        };
        if !is_image_marker_dims(dims) {
            return false;
        }
        let Some((key, tail)) = after_open.split_once(')') else {
            return false;
        };
        if key.is_empty() {
            return false;
        }
        rest = tail.trim_start();
    }
    true
}

pub(crate) fn is_oopz_image_message(raw: &Value) -> bool {
    let raw_type = str_any(raw, &["type"]);
    if raw_type.eq_ignore_ascii_case("IMAGE") {
        return true;
    }
    if !raw_type.is_empty() && !raw_type.eq_ignore_ascii_case("TEXT") {
        return false;
    }
    if raw.get("rawImage").is_some_and(Value::is_object) {
        return true;
    }
    if raw
        .get("attachments")
        .and_then(Value::as_array)
        .is_some_and(|atts| {
            atts.iter()
                .any(|a| str_any(a, &["attachmentType", "type"]).eq_ignore_ascii_case("IMAGE"))
        })
    {
        return true;
    }
    let content = raw
        .get("content")
        .and_then(Value::as_str)
        .or_else(|| raw.get("text").and_then(Value::as_str))
        .unwrap_or_default();
    has_oopz_image_marker(content)
}

pub(crate) fn resolve_dm_peer(person: &str, target: &str, self_uid: &str) -> String {
    if !self_uid.is_empty() && person == self_uid {
        target.to_owned()
    } else if !person.is_empty() && person != self_uid {
        person.to_owned()
    } else {
        target.to_owned()
    }
}

fn author_display(person: &str, cache: &OopzCache) -> (String, String) {
    let cached_person = cache.person(person);
    let author_name = cached_person.as_ref().map_or_else(
        || {
            if person.len() > 8 {
                person[..8].to_owned()
            } else {
                person.to_owned()
            }
        },
        |p| p.name.clone(),
    );
    let author_avatar = cached_person.map(|p| p.avatar).unwrap_or_default();
    (author_name, author_avatar)
}

fn resolve_message_kind(
    raw: &Value,
    raw_type: &str,
    content: &mut String,
    first_url: &str,
) -> (u8, &'static str) {
    if is_oopz_image_message(raw) {
        if first_url.starts_with("https://") {
            first_url.clone_into(content);
        }
        return (2, "IMAGE");
    }
    let (kind, summary) = match raw_type {
        "VIDEO" => (3, "VIDEO"),
        "FILE" => (4, "FILE"),
        "AUDIO" => (8, "AUDIO"),
        _ => (1, "TEXT"),
    };
    (kind, summary)
}

pub(crate) fn normalize_oopz_message(
    raw: &Value,
    is_dm: bool,
    self_uid: &str,
    cache: &OopzCache,
) -> Option<Value> {
    let msg_id = str_any(raw, &["messageId", "serverMessageId", "id"]);
    if msg_id.is_empty() {
        return None;
    }
    let area_id = str_any(raw, &["area"]);
    let channel_id = str_any(raw, &["channel"]);
    let person = str_any(raw, &["person", "uid", "sender"]);
    let target = str_any(raw, &["target"]);
    let resolved_target = if is_dm {
        resolve_dm_peer(&person, &target, self_uid)
    } else {
        target
    };
    let raw_ts = str_any(raw, &["timestamp"]);
    let create_at = if raw_ts.is_empty() {
        raw.get("timestamp")
            .and_then(Value::as_i64)
            .map_or(0, |v| if v > 10_000_000_000_000 { v / 1000 } else { v })
    } else {
        timestamp_to_ms(&raw_ts)
    };
    let resolved_area = if area_id.is_empty() && !is_dm {
        cache.area_of_channel(&channel_id).unwrap_or_default()
    } else {
        area_id
    };
    cache.remember_message(
        &msg_id,
        CachedMessage {
            area_id: resolved_area.clone(),
            channel_id: channel_id.clone(),
            raw_timestamp: raw_ts.clone(),
            person: person.clone(),
            is_dm,
            target_uid: resolved_target.clone(),
        },
    );
    if is_dm && !channel_id.is_empty() && !resolved_target.is_empty() {
        cache.remember_dm_target(&channel_id, &resolved_target);
    }

    let raw_type = str_any(raw, &["type"]);
    let mut content = raw
        .get("content")
        .and_then(Value::as_str)
        .or_else(|| raw.get("text").and_then(Value::as_str))
        .unwrap_or_default()
        .to_owned();
    let first_att = raw
        .get("attachments")
        .and_then(Value::as_array)
        .and_then(|a| a.first());
    let first_url = first_att.map(|a| str_any(a, &["url"])).unwrap_or_default();
    let (kind, summary_type) = resolve_message_kind(raw, &raw_type, &mut content, &first_url);
    let summary_type = if summary_type == "TEXT" {
        raw_type.as_str()
    } else {
        summary_type
    };

    let (author_name, author_avatar) = author_display(&person, cache);
    let is_bot = raw
        .get("senderIsBot")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let updated_at = raw.get("editTime").and_then(Value::as_i64).unwrap_or(0);
    let quote = raw
        .get("referenceMessage")
        .filter(|q| q.is_object())
        .and_then(|q| normalize_oopz_message(q, is_dm, self_uid, cache));

    Some(json!({
        "platform": "oopz",
        "id": msg_id,
        "rong_id": msg_id,
        "msg_id": msg_id,
        "channel_id": channel_id,
        "guild_id": resolved_area,
        "type": kind,
        "content": content,
        "create_at": create_at,
        "updated_at": updated_at,
        "raw_timestamp": raw_ts,
        "author": {
            "id": person,
            "username": author_name,
            "nickname": author_name,
            "avatar": author_avatar,
            "is_sys": is_bot
        },
        "quote": quote,
        "attachments": attachment_summary(first_att, summary_type),
        "oopzAttachments": raw.get("attachments").cloned().unwrap_or(Value::Null),
        "reactions": []
    }))
}
