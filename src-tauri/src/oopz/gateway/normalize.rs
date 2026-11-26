use std::collections::HashSet;

use serde_json::{Map, Value, json};

use super::super::cache::{CachedMessage, OopzCache};
use super::markers::{
    extract_oopz_mention_uids, parse_oopz_image_markers, parse_oopz_sticker_markers,
    valid_marker_id,
};
use super::protocol::{str_any, timestamp_to_ms};

fn attachment_summary(first_att: Option<&Value>, att_type: &str) -> Option<Value> {
    first_att.map(|a| {
        let mut obj = Map::new();
        obj.insert("type".into(), Value::String(att_type.to_lowercase()));
        obj.insert("url".into(), Value::String(str_any(a, &["url"])));
        obj.insert(
            "name".into(),
            Value::String(str_any(a, &["displayName", "name"])),
        );
        obj.insert(
            "size".into(),
            json!(a.get("fileSize").and_then(Value::as_u64).unwrap_or(0)),
        );
        let poster = str_any(a, &["previewImage"]);
        if !poster.is_empty() {
            obj.insert("poster".into(), Value::String(poster));
        }
        if let Some(w) = a.get("width").and_then(Value::as_u64).filter(|&n| n > 0) {
            obj.insert("width".into(), json!(w));
        }
        if let Some(h) = a.get("height").and_then(Value::as_u64).filter(|&n| n > 0) {
            obj.insert("height".into(), json!(h));
        }
        if let Some(d) = a
            .get("duration")
            .and_then(Value::as_f64)
            .filter(|&n| n.is_finite() && n > 0.0)
        {
            obj.insert("duration".into(), json!(d));
        }
        Value::Object(obj)
    })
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

fn author_display(
    person: &str,
    is_bot: bool,
    bot_type: &str,
    cache: &OopzCache,
) -> (String, String) {
    let cached_person = cache.person(person);
    let cached_name = cached_person
        .as_ref()
        .map(|p| p.name.as_str())
        .filter(|s| !s.is_empty());
    let author_name = if let Some(name) = cached_name {
        name.to_owned()
    } else if bot_type.eq_ignore_ascii_case("CHAT_ROBOT")
        || (is_bot && person.starts_with("chatrobot"))
    {
        "OOPZ 助手".to_owned()
    } else if is_bot {
        "机器人".to_owned()
    } else {
        person.chars().take(8).collect()
    };
    let author_avatar = cached_person.map(|p| p.avatar).unwrap_or_default();
    (author_name, author_avatar)
}

pub(super) fn build_mention_part(raw: &Value, content: &str, cache: &OopzCache) -> Vec<Value> {
    let mut uids = extract_oopz_mention_uids(content);
    let mut seen: HashSet<String> = uids.iter().cloned().collect();
    if let Some(list) = raw.get("mentionList").and_then(Value::as_array) {
        for item in list {
            let uid = str_any(item, &["person", "uid"]);
            if uid != "all" && uid != "here" && valid_marker_id(&uid) && seen.insert(uid.clone()) {
                uids.push(uid);
            }
        }
    }
    let mut out = Vec::new();
    for uid in uids {
        if let Some(p) = cache.person(&uid)
            && !p.name.is_empty()
        {
            out.push(json!({
                "id": p.uid,
                "username": p.name,
                "nickname": p.name,
                "avatar": p.avatar
            }));
        }
    }
    out
}

pub(super) fn normalize_oopz_cards(raw: &Value) -> Vec<Value> {
    let Some(cards) = raw.get("cards").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for card in cards {
        if !card.is_object() {
            continue;
        }
        let item_type = str_any(card, &["itemType", "type"]);
        let code = str_any(card, &["code"]);
        if !item_type.eq_ignore_ascii_case("AREA") && code.is_empty() {
            continue;
        }
        let name = str_any(card, &["areaName", "itemName"]);
        let status = str_any(card, &["status"]);
        let avatar = str_any(card, &["avatar", "areaAvatar"]);
        let url = if valid_marker_id(&code) {
            format!("https://oopz.cn/i/{code}")
        } else {
            String::new()
        };
        let mut obj = Map::new();
        obj.insert("type".into(), Value::String("oopz-invite".into()));
        obj.insert("name".into(), Value::String(name));
        obj.insert("code".into(), Value::String(code));
        obj.insert("status".into(), Value::String(status));
        obj.insert("avatar".into(), Value::String(avatar));
        obj.insert("url".into(), Value::String(url));
        if let Some(online) = card.get("onlineCount").and_then(Value::as_u64) {
            obj.insert("onlineCount".into(), json!(online));
        }
        if let Some(members) = card
            .get("subScribeNum")
            .or_else(|| card.get("memberCount"))
            .and_then(Value::as_u64)
        {
            obj.insert("memberCount".into(), json!(members));
        }
        out.push(Value::Object(obj));
    }
    out
}

struct KindOutcome {
    kind: u8,
    summary_type: &'static str,
    sticker: bool,
    official_stickers: Map<String, Value>,
}

pub(super) fn collect_official_stickers(
    content: &str,
    cache: &OopzCache,
) -> (Vec<String>, bool, Map<String, Value>) {
    let (sticker_ids, only_stickers) = parse_oopz_sticker_markers(content);
    let mut map = Map::new();
    for id in &sticker_ids {
        if let Some(st) = cache.official_sticker(id) {
            map.insert(
                st.id.clone(),
                json!({
                    "id": st.id,
                    "name": st.name,
                    "url": st.url,
                    "width": st.width,
                    "height": st.height
                }),
            );
        }
    }
    (sticker_ids, only_stickers, map)
}

fn is_pure_single_image(
    raw_type: &str,
    content: &str,
    atts: &[Value],
    first_att_type: &str,
    raw_image_url: &str,
) -> bool {
    let (img_keys, only_images) = parse_oopz_image_markers(content);
    if raw_type.eq_ignore_ascii_case("IMAGE") {
        return atts.len() <= 1
            && (content.trim().is_empty() || (only_images && img_keys.len() == 1));
    }
    if !raw_type.is_empty() && !raw_type.eq_ignore_ascii_case("TEXT") {
        return false;
    }
    (only_images && img_keys.len() == 1 && atts.len() <= 1)
        || (content.trim().is_empty()
            && atts.len() == 1
            && first_att_type.eq_ignore_ascii_case("IMAGE"))
        || (content.trim().is_empty() && !raw_image_url.is_empty() && atts.len() <= 1)
}

fn resolve_message_kind(
    raw: &Value,
    raw_type: &str,
    atts: &[Value],
    content: &mut String,
    cache: &OopzCache,
) -> KindOutcome {
    let first_att = atts.first();
    let first_url = first_att.map(|a| str_any(a, &["url"])).unwrap_or_default();
    let first_att_type = first_att
        .map(|a| str_any(a, &["attachmentType", "type"]))
        .unwrap_or_default();
    let raw_image_url = raw
        .get("rawImage")
        .map(|v| str_any(v, &["url"]))
        .unwrap_or_default();

    let is_custom_sticker = raw_type.eq_ignore_ascii_case("STICKER")
        || (content.trim().is_empty()
            && atts.len() == 1
            && first_att_type.eq_ignore_ascii_case("STICKER"));
    if is_custom_sticker {
        let has_https = first_url.starts_with("https://");
        if has_https {
            first_url.clone_into(content);
        } else {
            "[贴纸]".clone_into(content);
        }
        return KindOutcome {
            kind: if has_https { 2 } else { 1 },
            summary_type: "STICKER",
            sticker: has_https,
            official_stickers: Map::new(),
        };
    }

    let (sticker_ids, only_stickers, official_stickers) = collect_official_stickers(content, cache);
    if only_stickers && sticker_ids.len() == 1 {
        if let Some(st) = cache.official_sticker(&sticker_ids[0])
            && st.url.starts_with("https://")
        {
            st.url.clone_into(content);
            return KindOutcome {
                kind: 2,
                summary_type: "STICKER",
                sticker: true,
                official_stickers,
            };
        }
        return KindOutcome {
            kind: 1,
            summary_type: "TEXT",
            sticker: false,
            official_stickers,
        };
    }

    if is_pure_single_image(raw_type, content, atts, &first_att_type, &raw_image_url) {
        let best_url = if first_url.starts_with("https://") {
            first_url.as_str()
        } else if raw_image_url.starts_with("https://") {
            raw_image_url.as_str()
        } else {
            ""
        };
        best_url.clone_into(content);
        return KindOutcome {
            kind: 2,
            summary_type: "IMAGE",
            sticker: false,
            official_stickers,
        };
    }

    let (kind, summary_type) = match raw_type.to_ascii_uppercase().as_str() {
        "VIDEO" => (3, "VIDEO"),
        "FILE" => (4, "FILE"),
        "AUDIO" => (8, "AUDIO"),
        "" | "TEXT" if content.trim().is_empty() && atts.len() == 1 => {
            match first_att_type.to_ascii_uppercase().as_str() {
                "VIDEO" => (3, "VIDEO"),
                "FILE" => (4, "FILE"),
                "AUDIO" => (8, "AUDIO"),
                _ => (1, "TEXT"),
            }
        }
        _ => (1, "TEXT"),
    };
    KindOutcome {
        kind,
        summary_type,
        sticker: false,
        official_stickers,
    }
}

fn parse_create_at(raw: &Value, raw_ts: &str) -> i64 {
    if raw_ts.is_empty() {
        raw.get("timestamp")
            .and_then(Value::as_i64)
            .map_or(0, |v| if v > 10_000_000_000_000 { v / 1000 } else { v })
    } else {
        timestamp_to_ms(raw_ts)
    }
}

fn insert_optional_fields(
    obj: &mut Map<String, Value>,
    outcome: KindOutcome,
    mention_part: Vec<Value>,
    embeds: Vec<Value>,
) {
    if outcome.sticker {
        obj.insert("sticker".into(), Value::Bool(true));
    }
    if !outcome.official_stickers.is_empty() {
        obj.insert(
            "oopzStickers".into(),
            Value::Object(outcome.official_stickers),
        );
    }
    if !mention_part.is_empty() {
        let mut kmd = Map::new();
        kmd.insert("mention_part".into(), Value::Array(mention_part));
        obj.insert("kmarkdown".into(), Value::Object(kmd));
    }
    if !embeds.is_empty() {
        obj.insert("embeds".into(), Value::Array(embeds));
    }
}

fn build_author_json(raw: &Value, person: &str, raw_type: &str, cache: &OopzCache) -> Value {
    let is_bot = raw
        .get("senderIsBot")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let bot_type = str_any(raw, &["senderBotType"]);
    let is_sys = matches!(
        raw_type.to_ascii_uppercase().as_str(),
        "SYSTEM" | "SYS" | "NOTICE" | "TIP"
    );
    let (author_name, author_avatar) = author_display(person, is_bot, &bot_type, cache);
    json!({
        "id": person,
        "username": author_name,
        "nickname": author_name,
        "avatar": author_avatar,
        "bot": is_bot,
        "is_sys": is_sys
    })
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
    let create_at = parse_create_at(raw, &raw_ts);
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
    let atts = raw
        .get("attachments")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let outcome = resolve_message_kind(raw, &raw_type, atts, &mut content, cache);
    let summary_type = if outcome.summary_type == "TEXT" {
        raw_type.as_str()
    } else {
        outcome.summary_type
    };
    let quote = raw
        .get("referenceMessage")
        .filter(|q| q.is_object())
        .and_then(|q| normalize_oopz_message(q, is_dm, self_uid, cache));
    let mention_part = build_mention_part(raw, &content, cache);
    let embeds = normalize_oopz_cards(raw);

    let mut obj = Map::new();
    obj.insert("platform".into(), Value::String("oopz".into()));
    obj.insert("id".into(), Value::String(msg_id.clone()));
    obj.insert("rong_id".into(), Value::String(msg_id.clone()));
    obj.insert("msg_id".into(), Value::String(msg_id));
    obj.insert("channel_id".into(), Value::String(channel_id));
    obj.insert("guild_id".into(), Value::String(resolved_area));
    obj.insert("type".into(), json!(outcome.kind));
    obj.insert("content".into(), Value::String(content));
    obj.insert("create_at".into(), json!(create_at));
    obj.insert(
        "updated_at".into(),
        json!(raw.get("editTime").and_then(Value::as_i64).unwrap_or(0)),
    );
    obj.insert("raw_timestamp".into(), Value::String(raw_ts));
    obj.insert(
        "author".into(),
        build_author_json(raw, &person, &raw_type, cache),
    );
    obj.insert("quote".into(), quote.unwrap_or(Value::Null));
    obj.insert(
        "attachments".into(),
        attachment_summary(atts.first(), summary_type).unwrap_or(Value::Null),
    );
    obj.insert(
        "oopzAttachments".into(),
        raw.get("attachments").cloned().unwrap_or(Value::Null),
    );
    insert_optional_fields(&mut obj, outcome, mention_part, embeds);
    obj.insert("reactions".into(), Value::Array(Vec::new()));
    Some(Value::Object(obj))
}
