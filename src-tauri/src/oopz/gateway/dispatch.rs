use serde_json::{Value, json};

use super::super::cache::{OopzCache, OopzVoiceBusEvent};
use super::area_events::handle_area_frame;
use super::normalize::{
    build_mention_part, collect_official_stickers, normalize_oopz_cards, normalize_oopz_message,
    resolve_dm_peer,
};
use super::protocol::{
    Frame, int_any, parse_fps_value, parse_resolution_value, str_any, u64_any, unwrap_nested,
};
use crate::platform::types::GatewayEvent;

fn handle_chat_frame(
    body: &Value,
    is_dm: bool,
    self_uid: &str,
    cache: &OopzCache,
) -> Vec<GatewayEvent> {
    let data = unwrap_nested(body);
    let Some(norm) = normalize_oopz_message(&data, is_dm, self_uid, cache) else {
        return Vec::new();
    };
    let msg_id = str_any(&norm, &["id"]);
    let channel_id = str_any(&norm, &["channel_id"]);
    let from_uid = norm["author"]["id"].as_str().unwrap_or("").to_owned();
    let ts = norm["create_at"].as_i64().unwrap_or(0);
    let kind = norm["type"].as_u64().unwrap_or(1);
    let content = norm["content"].as_str().unwrap_or("").to_owned();
    if is_dm {
        let target = str_any(&data, &["target"]);
        let peer = resolve_dm_peer(&from_uid, &target, self_uid);
        if !channel_id.is_empty() && !peer.is_empty() {
            cache.remember_dm_target(&channel_id, &peer);
        }
        return vec![GatewayEvent::Event(json!({
            "platform": "oopz",
            "channelType": "PERSON",
            "type": "PRIVATE_MSG",
            "toUserId": peer,
            "target_id": peer,
            "fromUserId": from_uid,
            "msgId": msg_id,
            "msgTimestamp": ts,
            "content": { "type": kind, "content": content },
            "extra": {
                "type": kind,
                "code": channel_id,
                "raw_timestamp": norm["raw_timestamp"],
                "author": norm["author"],
                "quote": norm["quote"],
                "attachments": norm["attachments"],
                "kmarkdown": norm["kmarkdown"],
                "oopzAttachments": norm["oopzAttachments"],
                "oopzStickers": norm["oopzStickers"],
                "sticker": norm["sticker"],
                "embeds": norm["embeds"]
            }
        }))];
    }
    let area_id = str_any(&norm, &["guild_id"]);
    vec![GatewayEvent::Event(json!({
        "platform": "oopz",
        "channelType": "GROUP",
        "type": "CHANNEL_MSG",
        "toUserId": channel_id,
        "target_id": channel_id,
        "fromUserId": from_uid,
        "msgId": msg_id,
        "msgTimestamp": ts,
        "content": { "type": kind, "content": content },
        "extra": {
            "type": kind,
            "guild_id": area_id,
            "raw_timestamp": norm["raw_timestamp"],
            "author": norm["author"],
            "quote": norm["quote"],
            "attachments": norm["attachments"],
            "kmarkdown": norm["kmarkdown"],
            "oopzAttachments": norm["oopzAttachments"],
            "oopzStickers": norm["oopzStickers"],
            "sticker": norm["sticker"],
            "embeds": norm["embeds"]
        }
    }))]
}

fn handle_edit_frame(body: &Value, is_guild: bool, cache: &OopzCache) -> Vec<GatewayEvent> {
    let data = unwrap_nested(body);
    let msg_id = str_any(&data, &["messageId", "serverMessageId"]);
    let channel_id = str_any(&data, &["channel"]);
    if msg_id.is_empty() || channel_id.is_empty() {
        return Vec::new();
    }
    let text = data
        .get("text")
        .and_then(Value::as_str)
        .or_else(|| data.get("content").and_then(Value::as_str))
        .unwrap_or_default();
    let updated_at = int_any(&data, &["editTime"]);
    let mention_part = build_mention_part(&data, text, cache);
    let embeds = normalize_oopz_cards(&data);
    let (_, _, official_stickers) = collect_official_stickers(text, cache);
    let sys_type = if is_guild {
        "message_updated"
    } else {
        "private_message_updated"
    };
    let mut payload = json!({
        "rong_id": msg_id,
        "msg_id": msg_id,
        "content": text,
        "updated_at": updated_at,
        "embeds": embeds,
        "oopzStickers": Value::Object(official_stickers)
    });
    if !mention_part.is_empty() {
        payload["kmarkdown"] = json!({ "mention_part": mention_part });
    }
    if is_guild {
        payload["channel_id"] = Value::String(channel_id);
    } else {
        payload["code"] = Value::String(channel_id);
    }
    vec![GatewayEvent::Event(json!({
        "platform": "oopz",
        "type": "SYS_MSG",
        "content": { "type": sys_type, "body": payload }
    }))]
}

fn handle_recall_frame(body: &Value, is_guild: bool) -> Vec<GatewayEvent> {
    let data = unwrap_nested(body);
    let msg_id = str_any(&data, &["messageId", "serverMessageId"]);
    let channel_id = str_any(&data, &["channel"]);
    if msg_id.is_empty() || channel_id.is_empty() {
        return Vec::new();
    }
    let area_id = str_any(&data, &["area"]);
    let sys_type = if is_guild {
        "deleted_message"
    } else {
        "private_message_deleted"
    };
    let mut payload = json!({ "rong_id": msg_id, "msg_id": msg_id });
    if is_guild {
        payload["channel_id"] = Value::String(channel_id);
        payload["guild_id"] = Value::String(area_id);
    } else {
        payload["code"] = Value::String(channel_id);
    }
    vec![GatewayEvent::Event(json!({
        "platform": "oopz",
        "type": "SYS_MSG",
        "content": { "type": sys_type, "body": payload }
    }))]
}

fn handle_reaction_frame(body: &Value, is_guild: bool) -> Vec<GatewayEvent> {
    let data = unwrap_nested(body);
    let msg_id = str_any(&data, &["messageId", "serverMessageId"]);
    let channel_id = str_any(&data, &["channel"]);
    let emoji = str_any(&data, &["emoji"]);
    if msg_id.is_empty() || channel_id.is_empty() || emoji.is_empty() {
        return Vec::new();
    }
    let user_id = str_any(&data, &["person", "uid", "operator"]);
    let add = str_any(&data, &["type"]) != "WITHDRAWN";
    let sys_type = match (is_guild, add) {
        (true, true) => "added_reaction",
        (true, false) => "deleted_reaction",
        (false, true) => "private_add_reaction",
        (false, false) => "private_delete_reaction",
    };
    let mut payload = json!({
        "rong_id": msg_id,
        "msg_id": msg_id,
        "user_id": user_id,
        "emoji": { "id": emoji, "name": emoji }
    });
    if is_guild {
        payload["channel_id"] = Value::String(channel_id);
    } else {
        payload["code"] = Value::String(channel_id);
    }
    vec![GatewayEvent::Event(json!({
        "platform": "oopz",
        "type": "SYS_MSG",
        "content": { "type": sys_type, "body": payload }
    }))]
}

fn handle_voice_presence(body: &Value, joined: bool, cache: &OopzCache) -> Vec<GatewayEvent> {
    let data = unwrap_nested(body);
    let area = str_any(&data, &["area"]);
    let channel = str_any(&data, &["channel"]);
    let sys_type = if joined {
        "joined_channel"
    } else {
        "exited_channel"
    };
    let persons: Vec<String> = data
        .get("persons")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let mut out = Vec::new();
    for p_uid in persons {
        cache.set_voice_member(&area, &channel, &p_uid, joined);
        cache.emit_voice_bus(OopzVoiceBusEvent::PeerState {
            area: area.clone(),
            channel: channel.clone(),
            uid: p_uid.clone(),
            joined,
        });
        let info = cache.person(&p_uid);
        let name = info.as_ref().map(|x| x.name.clone()).unwrap_or_default();
        let avatar = info.map(|x| x.avatar).unwrap_or_default();
        out.push(GatewayEvent::Event(json!({
            "platform": "oopz",
            "type": "SYS_MSG",
            "content": {
                "type": sys_type,
                "body": {
                    "id": p_uid,
                    "username": name,
                    "nickname": name,
                    "avatar": avatar,
                    "channel": { "id": channel, "guild_id": area }
                }
            }
        })));
    }
    out
}

fn handle_live_frame(body: &Value, cache: &OopzCache) -> Vec<GatewayEvent> {
    let data = unwrap_nested(body);
    let area = str_any(&data, &["area"]);
    let channel = str_any(&data, &["channel"]);
    let uid = str_any(&data, &["uid"]);
    let in_live = str_any(&data, &["state"]) == "OPEN";
    let res = parse_resolution_value(&str_any(&data, &["dimensions"]));
    let fps = parse_fps_value(&str_any(&data, &["framerate"]));
    let limit = u64_any(&data, &["peopleLimit"]);
    let limit_u32 = u32::try_from(limit).unwrap_or(u32::MAX);
    if in_live && limit_u32 > 0 {
        cache.set_live_audience_limit(&channel, &uid, limit_u32);
    } else if !in_live {
        cache.set_live_audience_limit(&channel, &uid, 0);
    }
    cache.emit_voice_bus(OopzVoiceBusEvent::PeerState {
        area: area.clone(),
        channel: channel.clone(),
        uid: uid.clone(),
        joined: true,
    });
    vec![GatewayEvent::Event(json!({
        "platform": "oopz",
        "type": "SYS_MSG",
        "content": {
            "type": "live_status_changed",
            "body": {
                "user": {
                    "id": uid,
                    "live_info": {
                        "in_live": in_live,
                        "resolution": res,
                        "frame_rate": fps,
                        "live_start_time": 0,
                        "audience_count": 0,
                        "audience_limit": limit
                    }
                },
                "channel": { "id": channel, "guild_id": area }
            }
        }
    }))]
}

fn handle_control_frame(
    event: i64,
    body: &Value,
    self_uid: &str,
    cache: &OopzCache,
) -> Vec<GatewayEvent> {
    let data = unwrap_nested(body);
    let area = str_any(&data, &["area"]);
    match event {
        11 => {
            let disable_to = int_any(&data, &["disableTo"]);
            cache.emit_voice_bus(OopzVoiceBusEvent::VoiceDisabled {
                area: area.clone(),
                disable_to,
            });
            vec![GatewayEvent::Event(json!({
                "platform": "oopz",
                "type": "SYS_MSG",
                "target_id": area,
                "content": {
                    "type": "user_state_change",
                    "body": { "user_id": self_uid, "disableTo": disable_to }
                }
            }))]
        }
        13 => {
            let from = str_any(&data, &["from", "fromChannel"]);
            let to = str_any(&data, &["to", "toChannel"]);
            cache.emit_voice_bus(OopzVoiceBusEvent::Moved {
                area: area.clone(),
                to: to.clone(),
            });
            vec![GatewayEvent::Event(json!({
                "platform": "oopz",
                "type": "SYS_MSG",
                "content": {
                    "type": "move_to_channel",
                    "body": { "id": to, "area": area, "from": from }
                }
            }))]
        }
        17 => {
            let channel = str_any(&data, &["channel"]);
            cache.emit_voice_bus(OopzVoiceBusEvent::Kicked {
                area: area.clone(),
                channel: channel.clone(),
            });
            vec![GatewayEvent::Event(json!({
                "platform": "oopz",
                "type": "SYS_MSG",
                "content": {
                    "type": "exited_channel",
                    "body": {
                        "id": self_uid,
                        "kicked": true,
                        "channel": { "id": channel, "guild_id": area }
                    }
                }
            }))]
        }
        _ => Vec::new(),
    }
}

pub(super) fn handle_frame(frame: &Frame, self_uid: &str, cache: &OopzCache) -> Vec<GatewayEvent> {
    match frame.event {
        9 => handle_chat_frame(&frame.body, false, self_uid, cache),
        7 => handle_chat_frame(&frame.body, true, self_uid, cache),
        57 | 56 => handle_edit_frame(&frame.body, frame.event == 57, cache),
        8 | 6 => handle_recall_frame(&frame.body, frame.event == 8),
        32 | 31 => handle_reaction_frame(&frame.body, frame.event == 32),
        19 | 20 => handle_voice_presence(&frame.body, frame.event == 20, cache),
        33 => handle_live_frame(&frame.body, cache),
        11 | 13 | 17 => handle_control_frame(frame.event, &frame.body, self_uid, cache),
        14 | 15 | 18 | 52 | 53 | 59..=64 => handle_area_frame(frame.event, &frame.body, cache),
        _ => Vec::new(),
    }
}
