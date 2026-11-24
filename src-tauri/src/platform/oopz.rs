use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
#[cfg(windows)]
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager};

use super::{
    AccountGuard, AccountGuardCheck, Asset, Channel, ChannelKind, ChannelUnread, DmChat, DmPage,
    DmSent, DmUser, EmojiSet, GatewayEvent, GuildAccess, GuildMutes, History, LiveInfo, Member,
    MemberPage, MessageContext, MessageLocation, MuteKind, Overwrite, Platform, PlatformBackend,
    PreparedVoice, ReadyKind, Role, UploadProgress, VoiceStarter, VoiceUser, oopz_unavailable,
};
#[cfg(windows)]
use super::{PreparedShare, PreparedWatch};
use crate::audio::denoise::Mode;
use crate::commands::{
    AppState, GatewayStatus, emit_session_expired, expire_oopz, lock, oopz_api_and_cache,
    stop_voice_for, wake_voice, with_oopz, with_oopz_api,
};
use crate::error::{AppError, AppResult};
use crate::oopz::api::{OopzApi, OopzProfile};
use crate::oopz::auth::OopzCredential;
use crate::oopz::cache::{CachedMessage, CachedPerson, OopzCache};
use crate::oopz::gateway::{
    is_oopz_image_message, normalize_oopz_message, resolve_dm_peer, timestamp_to_ms,
};
#[cfg(windows)]
use crate::oopz::share::OopzShareSignaling;
use crate::oopz::voice::{OopzVoiceContext, start_with as start_oopz_voice};
#[cfg(windows)]
use crate::share::signaling::Vendor;
use crate::voice::{MicPrefs, Sink, VoiceSession};

pub(super) struct OopzBackend;

const VIEW_BIT: u64 = 1 << 11;
const SEND_BIT: u64 = 1 << 12;
const RECALL_BIT: u64 = 1 << 13;
const UPLOAD_BIT: u64 = 1 << 14;
const VOICE_CONNECT_BIT: u64 = 1 << 15;
const MOVE_VOICE_BIT: u64 = 1 << 16;
const MENTION_ALL_BIT: u64 = 1 << 17;
const REACT_BIT: u64 = 1 << 18;
const SPEAK_BIT: u64 = 1 << 23;
const DISABLE_VOICE_BIT: u64 = 1 << 25;
const MANAGE_CHANNEL_BIT: u64 = 1 << 5;
const REMOVE_MEMBER_BIT: u64 = 1 << 6;
const BLOCK_MEMBER_BIT: u64 = 1 << 7;
const BASE_MEMBER_BITS: u64 =
    VIEW_BIT | SEND_BIT | UPLOAD_BIT | VOICE_CONNECT_BIT | REACT_BIT | SPEAK_BIT;
const TEXT_SENTINEL_LIMIT: u64 = 2_147_483_647;

fn str_field(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn int_field(v: &Value, key: &str) -> Option<i64> {
    match v.get(key)? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

fn bool_field(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn id_list(v: &Value, key: &str) -> Vec<i64> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| match item {
                    Value::Number(n) => n.as_i64(),
                    Value::String(s) => s.parse().ok(),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn string_list(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().filter(|s| !s.is_empty()).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn privilege_bits(privileges: &Value) -> u64 {
    let mut bits = BASE_MEMBER_BITS;
    let Some(arr) = privileges.as_array() else {
        return bits;
    };
    for key in arr.iter().filter_map(Value::as_str) {
        bits |= match key {
            "MANAGE_CHANNEL" => MANAGE_CHANNEL_BIT,
            "REMOVE_MEMBER" => REMOVE_MEMBER_BIT,
            "BLOCK_MEMBER" => BLOCK_MEMBER_BIT,
            "RECALL_MESSAGE" => RECALL_BIT,
            "MOVE_VOICE" => MOVE_VOICE_BIT,
            "MENTION_ALL" => MENTION_ALL_BIT,
            "DISABLE_VOICE" => DISABLE_VOICE_BIT,
            _ => 0,
        };
    }
    bits
}

fn parse_subscribed_areas(data: &Value) -> AppResult<Value> {
    let Value::Array(items) = data else {
        return Err(AppError::Format("域列表响应格式异常".into()));
    };
    let mut out = Vec::new();
    for item in items {
        let id = str_field(item, "id");
        if id.is_empty() {
            continue;
        }
        let item_type = str_field(item, "itemType");
        if item_type.eq_ignore_ascii_case("TALKROOM") {
            continue;
        }
        out.push(serde_json::json!({
            "id": id,
            "name": str_field(item, "name"),
            "icon": str_field(item, "avatar"),
            "live_count": 0,
            "folder_id": str_field(item, "groupID"),
            "folder_name": str_field(item, "groupName"),
        }));
    }
    Ok(Value::Array(out))
}

fn parse_area_access(area_id: &str, data: &Value) -> AppResult<GuildAccess> {
    let Value::Object(_) = data else {
        return Err(AppError::Format("域信息格式异常".into()));
    };
    let role_info = data.get("areaRoleInfos").unwrap_or(&Value::Null);
    let master = bool_field(role_info, "isOwner");
    let my_roles = id_list(role_info, "roles");
    let base_bits = privilege_bits(role_info.get("privilegeKeys").unwrap_or(&Value::Null));
    let mut roles = vec![Role {
        id: 0,
        name: "全体成员".into(),
        color: 0,
        position: 0,
        hoist: false,
        permissions: base_bits,
    }];
    if let Some(list) = data.get("roleList").and_then(Value::as_array) {
        for r in list {
            let Some(id) = int_field(r, "roleID").filter(|&id| id != 0) else {
                continue;
            };
            roles.push(Role {
                id,
                name: str_field(r, "name"),
                color: 0,
                position: int_field(r, "sort").unwrap_or(0),
                hoist: bool_field(r, "isDisplay"),
                permissions: 0,
            });
        }
    }
    let default_enter = str_field(data, "defaultEnterChannelId");
    let default_channel_id = if default_enter.is_empty() {
        str_field(data, "homePageChannelId")
    } else {
        default_enter
    };
    let resolved_id = str_field(data, "id");
    Ok(GuildAccess {
        guild_id: if resolved_id.is_empty() {
            area_id.to_owned()
        } else {
            resolved_id
        },
        owner_id: String::new(),
        master,
        my_roles,
        roles,
        private_channels: string_list(data, "privateChannels"),
        default_channel_id,
    })
}

fn classify_channel_type(raw_kind: &str) -> (ChannelKind, i64, String) {
    match raw_kind.to_ascii_uppercase().as_str() {
        "TEXT" => (ChannelKind::Text, 1, String::new()),
        "VOICE" => (ChannelKind::Voice, 2, String::new()),
        "ARTICLE" => (ChannelKind::Article, 0, "ARTICLE".into()),
        _ => (ChannelKind::Unknown, -1, raw_kind.to_owned()),
    }
}

fn build_overwrites(kind: ChannelKind, secret: bool, settings: &Value) -> Vec<Overwrite> {
    let mut overwrites = Vec::new();
    if secret {
        overwrites.push(Overwrite {
            role_id: 0,
            allow: 0,
            deny: VIEW_BIT | VOICE_CONNECT_BIT,
        });
    }
    if kind == ChannelKind::Text && bool_field(settings, "textControlEnabled") {
        overwrites.push(Overwrite {
            role_id: 0,
            allow: 0,
            deny: SEND_BIT,
        });
        for role_id in id_list(settings, "textRoles") {
            overwrites.push(Overwrite {
                role_id,
                allow: SEND_BIT,
                deny: 0,
            });
        }
    }
    if kind == ChannelKind::Voice && bool_field(settings, "voiceControlEnabled") {
        overwrites.push(Overwrite {
            role_id: 0,
            allow: 0,
            deny: SPEAK_BIT,
        });
        for role_id in id_list(settings, "voiceRoles") {
            overwrites.push(Overwrite {
                role_id,
                allow: SPEAK_BIT,
                deny: 0,
            });
        }
    }
    overwrites
}

fn parse_channel_item(raw: &Value, parent_id: Option<String>, level: i64) -> Option<Channel> {
    let id = str_field(raw, "id");
    if id.is_empty() {
        return None;
    }
    let raw_type_str = str_field(raw, "type");
    let (kind, raw_type, raw_kind) = classify_channel_type(&raw_type_str);
    let settings = raw.get("settings").filter(|v| v.is_object()).unwrap_or(raw);
    let secret = bool_field(raw, "secret");
    let limit = if kind == ChannelKind::Voice {
        int_field(settings, "maxMember")
            .and_then(|n| u64::try_from(n).ok())
            .filter(|&n| n < TEXT_SENTINEL_LIMIT)
            .unwrap_or(0)
    } else {
        0
    };
    Some(Channel {
        id,
        name: str_field(raw, "name"),
        kind,
        raw_type,
        parent_id,
        level,
        limit,
        overwrites: build_overwrites(kind, secret, settings),
        user_overwrites: Vec::new(),
        has_password: bool_field(raw, "hasPassword") || bool_field(settings, "hasPassword"),
        permission_sync: false,
        users: Vec::new(),
        preview: String::new(),
        secret,
        home: str_field(raw, "tag") == "HOME_PAGE",
        temp: bool_field(raw, "isTemp"),
        raw_kind,
    })
}

fn parse_area_channels(data: &Value) -> AppResult<(Vec<Channel>, Vec<String>)> {
    let Value::Array(groups) = data else {
        return Err(AppError::Format("频道列表响应格式异常".into()));
    };
    let mut ordered: Vec<(i64, usize, &Value)> = groups
        .iter()
        .enumerate()
        .map(|(idx, g)| (int_field(g, "sort").unwrap_or(0), idx, g))
        .collect();
    ordered.sort_by_key(|&(sort, idx, _)| (sort, idx));

    let mut out = Vec::new();
    let mut voice_ids = Vec::new();
    let mut root_level: i64 = 0;

    for (_, _, group) in ordered {
        let group_id = str_field(group, "id");
        let group_name = str_field(group, "name");
        let is_system = bool_field(group, "system") || group_name == "无分类";
        let children = group
            .get("channels")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);

        if is_system || group_id.is_empty() {
            for child in children {
                if let Some(ch) = parse_channel_item(child, None, root_level) {
                    if ch.kind == ChannelKind::Voice {
                        voice_ids.push(ch.id.clone());
                    }
                    out.push(ch);
                    root_level += 1;
                }
            }
            continue;
        }

        out.push(Channel {
            id: group_id.clone(),
            name: group_name,
            kind: ChannelKind::Category,
            raw_type: 0,
            parent_id: None,
            level: root_level,
            limit: 0,
            overwrites: Vec::new(),
            user_overwrites: Vec::new(),
            has_password: false,
            permission_sync: false,
            users: Vec::new(),
            preview: String::new(),
            secret: false,
            home: false,
            temp: false,
            raw_kind: String::new(),
        });
        root_level += 1;

        for (child_idx, child) in children.iter().enumerate() {
            let level = i64::try_from(child_idx).unwrap_or(i64::MAX);
            if let Some(ch) = parse_channel_item(child, Some(group_id.clone()), level) {
                if ch.kind == ChannelKind::Voice {
                    voice_ids.push(ch.id.clone());
                }
                out.push(ch);
            }
        }
    }

    Ok((out, voice_ids))
}

fn parse_resolution_height(dimensions: &str) -> u32 {
    let trimmed = dimensions.trim();
    if let Some((_, h)) = trimmed.split_once(['x', 'X', '×', '*'])
        && let Ok(val) = h.trim().parse::<u32>()
    {
        return val;
    }
    trimmed.trim_end_matches(['p', 'P']).parse().unwrap_or(0)
}

fn parse_frame_rate(raw: &Value) -> u32 {
    match raw {
        Value::Number(n) => n.as_u64().and_then(|v| u32::try_from(v).ok()).unwrap_or(0),
        Value::String(s) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

struct PersonSummary {
    name: String,
    pid: String,
    common_id: String,
    avatar: String,
}

fn build_person_map(data: Option<Value>) -> HashMap<String, PersonSummary> {
    let mut map = HashMap::new();
    let Some(Value::Array(items)) = data else {
        return map;
    };
    for p in items {
        let uid = str_field(&p, "uid");
        if uid.is_empty() {
            continue;
        }
        let pid = str_field(&p, "pid");
        let common_id = {
            let cid = str_field(&p, "userCommonId");
            if cid.is_empty() { pid.clone() } else { cid }
        };
        map.insert(
            uid,
            PersonSummary {
                name: str_field(&p, "name"),
                pid,
                common_id,
                avatar: str_field(&p, "avatar"),
            },
        );
    }
    map
}

fn build_nickname_map(data: Option<Value>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(obj) = data.and_then(|v| v.get("nicknames").and_then(Value::as_object).cloned())
    else {
        return map;
    };
    for (uid, val) in obj {
        if let Some(nick) = val.as_str().filter(|s| !s.is_empty()) {
            map.insert(uid, nick.to_owned());
        }
    }
    map
}

fn attach_voice_users(
    channels: &mut [Channel],
    members_data: &Value,
    persons: &HashMap<String, PersonSummary>,
    nicknames: &HashMap<String, String>,
) {
    let Some(by_chan) = members_data
        .get("channelMembers")
        .and_then(Value::as_object)
    else {
        return;
    };
    for ch in channels.iter_mut() {
        if ch.kind != ChannelKind::Voice {
            continue;
        }
        let Some(rows) = by_chan.get(&ch.id).and_then(Value::as_array) else {
            continue;
        };
        let mut users = Vec::new();
        let mut seen = HashSet::new();
        for row in rows {
            let uid = str_field(row, "uid");
            if uid.is_empty() || !seen.insert(uid.clone()) {
                continue;
            }
            let person = persons.get(&uid);
            let nickname = nicknames.get(&uid).cloned().unwrap_or_default();
            let sharing = str_field(row, "screenSharingState").eq_ignore_ascii_case("OPEN");
            let live = sharing.then(|| LiveInfo {
                resolution: parse_resolution_height(&str_field(row, "dimensions")),
                frame_rate: parse_frame_rate(row.get("framerate").unwrap_or(&Value::Null)),
                start_time: 0,
                audience_count: 0,
                audience_limit: int_field(row, "peopleLimit")
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(0),
            });
            let pid_val = person.map(|p| p.pid.clone()).unwrap_or_default();
            let cid_val = person.map(|p| p.common_id.clone()).unwrap_or_default();
            users.push(VoiceUser {
                id: uid,
                username: person.map(|p| p.name.clone()).unwrap_or_default(),
                nickname,
                identify_num: if pid_val.is_empty() {
                    cid_val.clone()
                } else {
                    pid_val.clone()
                },
                avatar: person.map(|p| p.avatar.clone()).unwrap_or_default(),
                live,
                pid: pid_val,
                common_id: cid_val,
            });
        }
        ch.users = users;
    }
}

struct OopzAccountGuard {
    uid: String,
    signature: String,
}

impl AccountGuardCheck for OopzAccountGuard {
    fn matches(&self, state: &Mutex<AppState>) -> AppResult<bool> {
        Ok(lock(state)?
            .oopz
            .as_ref()
            .is_some_and(|o| o.cred.uid == self.uid && o.cred.signature == self.signature))
    }
}

struct OopzVoiceStarter {
    ctx: OopzVoiceContext,
    signature: String,
}

impl VoiceStarter for OopzVoiceStarter {
    fn still_valid(&self, state: &Mutex<AppState>) -> AppResult<()> {
        let s = lock(state)?;
        let cred = &s.oopz.as_ref().ok_or(AppError::NotLoggedIn)?.cred;
        if cred.uid != self.ctx.self_uid || cred.signature != self.signature {
            return Err(AppError::Unauthorized("登录状态已变更".into()));
        }
        Ok(())
    }

    fn prefetch_denoise_license(&self, _mode: Mode) {}

    fn unauthorized_handler(&self, app: AppHandle) -> Box<dyn Fn(String) + Send + Sync> {
        let uid = self.ctx.self_uid.clone();
        let sig = self.signature.clone();
        Box::new(move |msg| {
            if !expire_oopz(&app.state::<Mutex<AppState>>(), &uid, &sig) {
                return;
            }
            stop_voice_for(&app, Some(Platform::Oopz));
            let _ = emit_session_expired(&app, Platform::Oopz, msg);
        })
    }

    fn start(
        self: Box<Self>,
        _channel_id: String,
        generation: u64,
        sink: Sink,
        mic: MicPrefs,
    ) -> VoiceSession {
        start_oopz_voice(self.ctx, generation, sink, mic)
    }
}

fn cache_person_map(
    cache: &OopzCache,
    persons: &HashMap<String, PersonSummary>,
    nicknames: &HashMap<String, String>,
) {
    for (uid, p) in persons {
        let nick = nicknames.get(uid).cloned().unwrap_or_default();
        let name = if nick.is_empty() {
            p.name.clone()
        } else {
            nick
        };
        cache.remember_person(CachedPerson {
            uid: uid.clone(),
            pid: p.pid.clone(),
            common_id: p.common_id.clone(),
            name,
            avatar: p.avatar.clone(),
        });
    }
}

async fn resolve_area_id(
    backend: &OopzBackend,
    state: &Mutex<AppState>,
    channel_id: &str,
    explicit_guild: Option<&str>,
) -> AppResult<String> {
    if let Some(g) = explicit_guild.filter(|s| !s.is_empty()) {
        return Ok(g.to_owned());
    }
    let cached = {
        let s = lock(state)?;
        s.oopz.as_ref().ok_or(AppError::NotLoggedIn)?;
        s.oopz_cache.area_of_channel(channel_id)
    };
    if let Some(area) = cached {
        return Ok(area);
    }
    backend.channel_guild(state, channel_id).await
}

fn build_reaction_map(raw: &Value) -> HashMap<String, Vec<Value>> {
    let mut map = HashMap::new();
    let Some(arr) = raw.as_array() else {
        return map;
    };
    for entry in arr {
        let msg_id = str_field(entry, "messageId");
        if msg_id.is_empty() {
            continue;
        }
        let mut items = Vec::new();
        if let Some(emojis) = entry.get("emojis").and_then(Value::as_array) {
            for e in emojis {
                let id = str_field(e, "emoji");
                let count = int_field(e, "personCount").unwrap_or(0);
                if id.is_empty() || count <= 0 {
                    continue;
                }
                items.push(json!({
                    "emoji": { "id": id, "name": id },
                    "count": count,
                    "me": bool_field(e, "me")
                }));
            }
        }
        map.insert(msg_id, items);
    }
    map
}

fn attach_detail_map(raw: &Value) -> HashMap<String, Value> {
    let mut map = HashMap::new();
    for key in ["images", "videos", "files"] {
        let Some(arr) = raw.get(key).and_then(Value::as_array) else {
            continue;
        };
        for item in arr {
            let msg_id = str_field(item, "messageId");
            if msg_id.is_empty() {
                continue;
            }
            let inner = item
                .get("rawImage")
                .or_else(|| item.get("rawVideo"))
                .or_else(|| item.get("file"));
            if let Some(att) = inner.filter(|v| v.is_object()) {
                map.insert(msg_id, att.clone());
            }
        }
    }
    map
}

#[derive(Clone, Copy)]
struct MessageScope<'a> {
    area_id: &'a str,
    channel_id: &'a str,
    is_dm: bool,
    self_uid: &'a str,
}

fn enrich_raw_messages(
    rows: &[Value],
    refs: &HashMap<String, Value>,
    details: &HashMap<String, Value>,
    reactions: &HashMap<String, Vec<Value>>,
    scope: MessageScope<'_>,
    cache: &OopzCache,
) -> Vec<Value> {
    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let mut raw = row.clone();
        if let Some(obj) = raw.as_object_mut() {
            if !scope.area_id.is_empty() && str_field(row, "area").is_empty() {
                obj.insert("area".into(), Value::String(scope.area_id.to_owned()));
            }
            if !scope.channel_id.is_empty() && str_field(row, "channel").is_empty() {
                obj.insert("channel".into(), Value::String(scope.channel_id.to_owned()));
            }
            if !obj.get("referenceMessage").is_some_and(Value::is_object) {
                let ref_id = str_field(row, "referenceMessageId");
                if let Some(ref_val) = refs.get(&ref_id) {
                    obj.insert("referenceMessage".into(), ref_val.clone());
                }
            }
            let msg_id = str_field(row, "messageId");
            let empty_atts = obj
                .get("attachments")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty);
            if empty_atts && let Some(att) = details.get(&msg_id) {
                obj.insert("attachments".into(), Value::Array(vec![att.clone()]));
            }
        }
        if let Some(mut msg) = normalize_oopz_message(&raw, scope.is_dm, scope.self_uid, cache) {
            let msg_id = str_field(row, "messageId");
            if let Some(r_list) = reactions.get(&msg_id)
                && let Some(obj) = msg.as_object_mut()
            {
                obj.insert("reactions".into(), Value::Array(r_list.clone()));
            }
            items.push(msg);
        }
    }
    items.sort_by_key(|m| int_field(m, "create_at").unwrap_or(0));
    items
}

async fn hydrate_message_rows(
    api: &OopzApi,
    cache: &OopzCache,
    area_id: &str,
    channel_id: &str,
    is_dm: bool,
    self_uid: &str,
    data: &Value,
) -> Vec<Value> {
    let rows = data
        .get("messages")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    if rows.is_empty() {
        return Vec::new();
    }
    let mut missing_uids = Vec::new();
    let mut seen_uids = HashSet::new();
    let mut msg_ids = Vec::new();
    let mut media_reqs: Vec<(&str, &str)> = Vec::new();
    for r in rows {
        for key in ["person", "target"] {
            let uid = str_field(r, key);
            if !uid.is_empty() && cache.person(&uid).is_none() && seen_uids.insert(uid.clone()) {
                missing_uids.push(uid);
            }
        }
        if let Some(id) = r
            .get("messageId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            msg_ids.push(id);
            let kind = r.get("type").and_then(Value::as_str).unwrap_or("");
            let has_atts = r
                .get("attachments")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
            if !has_atts {
                if matches!(kind, "IMAGE" | "VIDEO" | "FILE") {
                    media_reqs.push((id, kind));
                } else if is_oopz_image_message(r) {
                    media_reqs.push((id, "IMAGE"));
                }
            }
        }
    }
    if !missing_uids.is_empty() {
        let (p_res, n_res) = tokio::join!(api.person_infos(&missing_uids), async {
            if area_id.is_empty() {
                Ok(Value::Null)
            } else {
                api.user_area_nicknames(area_id, &missing_uids).await
            }
        });
        let persons = build_person_map(p_res.ok());
        let nicks = build_nickname_map(n_res.ok());
        cache_person_map(cache, &persons, &nicks);
    }
    let (react_res, fetched_media) = tokio::join!(
        api.message_reactions(is_dm, &msg_ids),
        api.message_details(is_dm, &media_reqs)
    );
    let reactions = react_res
        .ok()
        .map(|v| build_reaction_map(&v))
        .unwrap_or_default();
    let details = fetched_media
        .ok()
        .map(|v| attach_detail_map(&v))
        .unwrap_or_default();
    let mut refs = HashMap::new();
    if let Some(ref_arr) = data.get("referenceMessages").and_then(Value::as_array) {
        for r in ref_arr {
            let id = str_field(r, "messageId");
            if !id.is_empty() {
                refs.insert(id, r.clone());
            }
        }
    }
    enrich_raw_messages(
        rows,
        &refs,
        &details,
        &reactions,
        MessageScope {
            area_id,
            channel_id,
            is_dm,
            self_uid,
        },
        cache,
    )
}

#[derive(Clone, Copy)]
struct MetaNeed {
    raw_ts: bool,
    person: bool,
}

struct ResolvedMessageMeta {
    area: String,
    channel: String,
    raw_ts: String,
    target_uid: String,
    person: String,
}

fn resolve_anchor(person: &str, self_uid: &str) -> String {
    if person.is_empty() {
        self_uid.to_owned()
    } else {
        person.to_owned()
    }
}

fn first_non_empty(primary: Option<&str>, fallback: Option<&str>) -> Option<String> {
    primary
        .filter(|s| !s.is_empty())
        .or_else(|| fallback.filter(|s| !s.is_empty()))
        .map(str::to_owned)
}

async fn fetch_message_meta_row(
    api: &OopzApi,
    cache: &OopzCache,
    is_dm: bool,
    self_uid: &str,
    msg_id: &str,
    meta: &mut ResolvedMessageMeta,
) {
    let area = if is_dm { "" } else { &meta.area };
    let Ok(hist) = api.messages_before(area, &meta.channel, 50, None).await else {
        return;
    };
    let Some(rows) = hist.get("messages").and_then(Value::as_array) else {
        return;
    };
    for r in rows {
        if str_field(r, "messageId") != msg_id {
            continue;
        }
        let fetched_ts = str_field(r, "timestamp");
        let fetched_person = str_field(r, "person");
        let fetched_target = str_field(r, "target");
        if meta.raw_ts.is_empty() {
            meta.raw_ts.clone_from(&fetched_ts);
        }
        if meta.person.is_empty() {
            meta.person.clone_from(&fetched_person);
        }
        if is_dm && meta.target_uid.is_empty() {
            meta.target_uid = resolve_dm_peer(&fetched_person, &fetched_target, self_uid);
        }
        cache.remember_message(
            msg_id,
            CachedMessage {
                area_id: meta.area.clone(),
                channel_id: meta.channel.clone(),
                raw_timestamp: if fetched_ts.is_empty() {
                    meta.raw_ts.clone()
                } else {
                    fetched_ts
                },
                person: if fetched_person.is_empty() {
                    meta.person.clone()
                } else {
                    fetched_person
                },
                is_dm,
                target_uid: meta.target_uid.clone(),
            },
        );
        break;
    }
}

async fn resolve_message_meta(
    api: &OopzApi,
    cache: &OopzCache,
    msg_id: &str,
    ctx: &MessageContext,
    is_dm: bool,
    self_uid: &str,
    need: MetaNeed,
) -> AppResult<ResolvedMessageMeta> {
    let cached = cache.message_meta(msg_id);
    let cached_ref = cached.as_ref();
    let area = first_non_empty(
        ctx.guild_id.as_deref(),
        cached_ref.map(|c| c.area_id.as_str()),
    )
    .or_else(|| {
        ctx.channel_id
            .as_deref()
            .and_then(|c| cache.area_of_channel(c))
    })
    .unwrap_or_default();
    let channel = first_non_empty(
        ctx.channel_id.as_deref(),
        cached_ref.map(|c| c.channel_id.as_str()),
    )
    .ok_or_else(|| AppError::Other("缺少 OOPZ 消息所属频道".into()))?;
    if !is_dm && area.is_empty() {
        return Err(AppError::Other("缺少 OOPZ 消息所属域".into()));
    }
    let raw_ts = first_non_empty(
        ctx.raw_timestamp.as_deref(),
        cached_ref.map(|c| c.raw_timestamp.as_str()),
    )
    .unwrap_or_default();
    let target_uid = first_non_empty(
        ctx.target_id.as_deref(),
        cached_ref.map(|c| c.target_uid.as_str()),
    )
    .or_else(|| is_dm.then(|| cache.dm_target(&channel)).flatten())
    .unwrap_or_default();
    let person = first_non_empty(
        ctx.anchor_id.as_deref(),
        cached_ref.map(|c| c.person.as_str()),
    )
    .unwrap_or_default();
    let mut meta = ResolvedMessageMeta {
        area,
        channel,
        raw_ts,
        target_uid,
        person,
    };
    let missing_ts = need.raw_ts && meta.raw_ts.is_empty();
    let missing_person = need.person && meta.person.is_empty();
    let missing_dm_peer = is_dm && meta.target_uid.is_empty();
    if missing_ts || missing_person || missing_dm_peer {
        fetch_message_meta_row(api, cache, is_dm, self_uid, msg_id, &mut meta).await;
    }
    Ok(meta)
}

fn format_dm_preview(msg: &Value) -> String {
    if is_oopz_image_message(msg) {
        return "[图片]".into();
    }
    let text = str_field(msg, "content");
    if text.is_empty() {
        match str_field(msg, "type").as_str() {
            "VIDEO" => "[视频]".into(),
            "FILE" => "[文件]".into(),
            "AUDIO" => "[语音]".into(),
            _ => str_field(msg, "text"),
        }
    } else {
        text
    }
}

fn build_oopz_attachment(cache: &OopzCache, content: &str) -> (String, Vec<Value>) {
    if let Some(asset) = cache.upload_by_url(content) {
        let w = asset.width.unwrap_or(0);
        let h = asset.height.unwrap_or(0);
        let file_key = asset.file_key.unwrap_or_default();
        let att = json!({
            "fileKey": file_key,
            "url": asset.url,
            "width": w,
            "height": h,
            "fileSize": asset.file_size.unwrap_or(0),
            "hash": asset.hash.unwrap_or_default(),
            "animated": asset.animated.unwrap_or(false),
            "displayName": asset.display_name.unwrap_or_default(),
            "attachmentType": "IMAGE"
        });
        let text = if !file_key.is_empty() && w > 0 && h > 0 {
            format!("![IMAGEw{w}h{h}]({file_key})")
        } else {
            content.to_owned()
        };
        return (text, vec![att]);
    }
    (content.to_owned(), Vec::new())
}

fn now_millis() -> i64 {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    i64::try_from(millis).unwrap_or(i64::MAX)
}

async fn oopz_self_detail(
    state: &Mutex<AppState>,
    api: &OopzApi,
    cred: &OopzCredential,
) -> AppResult<OopzProfile> {
    let profile = api.self_detail(&cred.uid).await;
    if matches!(profile, Err(AppError::Unauthorized(_))) {
        expire_oopz(state, &cred.uid, &cred.signature);
    }
    profile
}

#[async_trait::async_trait]
impl PlatformBackend for OopzBackend {
    async fn me(&self, state: &Mutex<AppState>) -> AppResult<Value> {
        let uid = lock(state)?
            .oopz
            .as_ref()
            .ok_or(AppError::NotLoggedIn)?
            .cred
            .uid
            .clone();
        let (profile, cache) = with_oopz(state, move |api, cache, _| async move {
            let profile = api.self_detail(&uid).await?;
            Ok((profile, cache))
        })
        .await?;
        cache.remember_person(CachedPerson {
            uid: profile.uid.clone(),
            pid: profile.pid.clone(),
            common_id: profile.pid.clone(),
            name: profile.name.clone(),
            avatar: profile.avatar.clone(),
        });
        Ok(json!({
            "id": profile.uid,
            "username": profile.name,
            "nickname": profile.name,
            "identify_num": profile.pid,
            "pid": profile.pid,
            "avatar": profile.avatar,
            "platform": "oopz"
        }))
    }

    async fn guilds(&self, state: &Mutex<AppState>) -> AppResult<Value> {
        let (data, cache) = with_oopz(state, |api, cache, _| async move {
            let data = api.subscribed_areas().await?;
            Ok((data, cache))
        })
        .await?;
        let parsed = parse_subscribed_areas(&data)?;
        if let Some(arr) = parsed.as_array() {
            let ids: Vec<String> = arr
                .iter()
                .filter_map(|v| {
                    v.get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                })
                .collect();
            cache.set_areas(ids);
        }
        Ok(parsed)
    }

    async fn guild_folders(&self, state: &Mutex<AppState>) -> AppResult<Value> {
        lock(state)?.oopz.as_ref().ok_or(AppError::NotLoggedIn)?;
        Ok(Value::Array(Vec::new()))
    }

    async fn channels(&self, state: &Mutex<AppState>, guild_id: &str) -> AppResult<Vec<Channel>> {
        let area_id = guild_id.to_owned();
        let (api, cache, raw_channels) = with_oopz(state, move |api, cache, _| async move {
            let data = api.area_channels(&area_id).await?;
            Ok((api, cache, data))
        })
        .await?;

        let (mut channels, voice_ids) = parse_area_channels(&raw_channels)?;
        if voice_ids.is_empty() {
            cache.record_channels(guild_id, &channels);
            return Ok(channels);
        }

        let members_data = match api.voice_members_by_channels(guild_id, &voice_ids).await {
            Ok(data) => data,
            Err(e) => {
                log::warn!("获取 OOPZ 语音频道成员失败：{e}");
                cache.record_channels(guild_id, &channels);
                return Ok(channels);
            }
        };

        let mut uids = Vec::new();
        let mut seen = HashSet::new();
        if let Some(map) = members_data
            .get("channelMembers")
            .and_then(Value::as_object)
        {
            for rows in map.values().filter_map(Value::as_array) {
                for row in rows {
                    let uid = str_field(row, "uid");
                    if !uid.is_empty() && seen.insert(uid.clone()) {
                        uids.push(uid);
                    }
                }
            }
        }
        if !uids.is_empty() {
            let (persons_res, nicks_res) = tokio::join!(
                api.person_infos(&uids),
                api.user_area_nicknames(guild_id, &uids)
            );
            let persons = build_person_map(match persons_res {
                Ok(v) => Some(v),
                Err(e) => {
                    log::warn!("获取 OOPZ 成员资料失败：{e}");
                    None
                }
            });
            let nicknames = build_nickname_map(match nicks_res {
                Ok(v) => Some(v),
                Err(e) => {
                    log::warn!("获取 OOPZ 成员域昵称失败：{e}");
                    None
                }
            });
            cache_person_map(&cache, &persons, &nicknames);
            attach_voice_users(&mut channels, &members_data, &persons, &nicknames);
        }
        cache.record_channels(guild_id, &channels);
        Ok(channels)
    }

    async fn channel_guild(&self, state: &Mutex<AppState>, channel_id: &str) -> AppResult<String> {
        let cache = {
            let s = lock(state)?;
            s.oopz.as_ref().ok_or(AppError::NotLoggedIn)?;
            s.oopz_cache.clone()
        };
        if let Some(area) = cache.area_of_channel(channel_id) {
            return Ok(area);
        }
        let mut areas = cache.areas();
        if areas.is_empty() {
            let _ = self.guilds(state).await?;
            areas = cache.areas();
        }
        for area in areas {
            let _ = self.channels(state, &area).await?;
            if let Some(found) = cache.area_of_channel(channel_id) {
                return Ok(found);
            }
        }
        Err(AppError::Other("未找到所属域".into()))
    }

    async fn guild_access(
        &self,
        state: &Mutex<AppState>,
        guild_id: &str,
    ) -> AppResult<GuildAccess> {
        let area_id = guild_id.to_owned();
        let data = with_oopz_api(
            state,
            move |api| async move { api.area_info(&area_id).await },
        )
        .await?;
        parse_area_access(guild_id, &data)
    }

    async fn members(
        &self,
        state: &Mutex<AppState>,
        guild_id: &str,
        _channel_id: Option<&str>,
        page: u32,
    ) -> AppResult<MemberPage> {
        let p = page.max(1);
        let offset_start = u64::from(p - 1) * 50;
        let offset_end = offset_start + 49;
        let area_id = guild_id.to_owned();
        let (api, cache, data) = with_oopz(state, move |api, cache, _| async move {
            let data = api.area_members(&area_id, offset_start, offset_end).await?;
            Ok((api, cache, data))
        })
        .await?;
        let rows = data
            .get("members")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        let uids: Vec<String> = rows
            .iter()
            .filter_map(|r| {
                let u = str_field(r, "uid");
                (!u.is_empty()).then_some(u)
            })
            .collect();
        let (persons, nicks) = if uids.is_empty() {
            (HashMap::new(), HashMap::new())
        } else {
            let (p_res, n_res) = tokio::join!(
                api.person_infos(&uids),
                api.user_area_nicknames(guild_id, &uids)
            );
            let persons = build_person_map(p_res.ok());
            let nicks = build_nickname_map(n_res.ok());
            cache_person_map(&cache, &persons, &nicks);
            (persons, nicks)
        };
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let uid = str_field(row, "uid");
            if uid.is_empty() {
                continue;
            }
            let person = persons.get(&uid);
            let nickname = nicks.get(&uid).cloned().unwrap_or_default();
            let role_id = int_field(row, "role").unwrap_or(-1);
            let roles = if role_id > 0 {
                vec![role_id]
            } else {
                Vec::new()
            };
            let pid_val = person.map(|x| x.pid.clone()).unwrap_or_default();
            let cid_val = person.map(|x| x.common_id.clone()).unwrap_or_default();
            items.push(Member {
                id: uid,
                username: person.map(|x| x.name.clone()).unwrap_or_default(),
                nickname,
                identify_num: if pid_val.is_empty() {
                    cid_val.clone()
                } else {
                    pid_val.clone()
                },
                avatar: person.map(|x| x.avatar.clone()).unwrap_or_default(),
                online: int_field(row, "online").unwrap_or(0) != 0,
                bot: false,
                roles,
                color: 0,
                pid: pid_val,
                common_id: cid_val,
            });
        }
        let total = int_field(&data, "totalCount")
            .and_then(|n| u64::try_from(n).ok())
            .unwrap_or_else(|| u64::try_from(items.len()).unwrap_or(0));
        let online = u64::try_from(items.iter().filter(|m| m.online).count()).unwrap_or(0);
        let offline = total.saturating_sub(online);
        let page_total = u32::try_from(total.div_ceil(50)).unwrap_or(u32::MAX).max(1);
        Ok(MemberPage {
            items,
            page: p,
            page_total,
            total,
            online,
            offline,
        })
    }

    async fn subscribe_members(
        &self,
        state: &Mutex<AppState>,
        _channel_id: &str,
        _start: i64,
        _end: i64,
    ) -> AppResult<()> {
        lock(state)?.oopz.as_ref().ok_or(AppError::NotLoggedIn)?;
        Ok(())
    }

    async fn activate_guild(&self, state: &Mutex<AppState>, guild_id: &str) -> AppResult<Value> {
        let area_id = guild_id.to_owned();
        let (data, cache) = with_oopz(state, move |api, cache, _| async move {
            let data = api.enter_area(&area_id).await?;
            Ok((data, cache))
        })
        .await?;
        let mut areas = cache.areas();
        if !areas.iter().any(|a| a == guild_id) {
            areas.push(guild_id.to_owned());
            cache.set_areas(areas);
        }
        Ok(data)
    }

    async fn emojis(&self, state: &Mutex<AppState>) -> AppResult<EmojiSet> {
        lock(state)?.oopz.as_ref().ok_or(AppError::NotLoggedIn)?;
        Ok(EmojiSet::default())
    }

    async fn messages(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        before: Option<&str>,
        guild_id: Option<&str>,
    ) -> AppResult<History> {
        let area_id = resolve_area_id(self, state, channel_id, guild_id).await?;
        let cid = channel_id.to_owned();
        let before = before.map(str::to_owned);
        let area = area_id.clone();
        let (api, cache, self_uid, data) = with_oopz(state, move |api, cache, cred| async move {
            let data = api
                .messages_before(&area, &cid, 50, before.as_deref())
                .await?;
            Ok((api, cache, cred.uid, data))
        })
        .await?;
        let items =
            hydrate_message_rows(&api, &cache, &area_id, channel_id, false, &self_uid, &data).await;
        let end = items.len() < 50;
        Ok(History { items, end })
    }

    async fn messages_after(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        after: &str,
        guild_id: Option<&str>,
    ) -> AppResult<History> {
        let history = self.messages(state, channel_id, None, guild_id).await?;
        let after_pos = history
            .items
            .iter()
            .position(|m| str_field(m, "id") == after);
        let items = if let Some(pos) = after_pos {
            history.items.into_iter().skip(pos + 1).collect()
        } else {
            Vec::new()
        };
        Ok(History { items, end: true })
    }

    async fn locate_message(
        &self,
        state: &Mutex<AppState>,
        _msg_id: &str,
    ) -> AppResult<Option<MessageLocation>> {
        lock(state)?.oopz.as_ref().ok_or(AppError::NotLoggedIn)?;
        Ok(None)
    }

    async fn send_message(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        kind: u8,
        content: &str,
        quote: Option<&str>,
        guild_id: Option<&str>,
    ) -> AppResult<Value> {
        let area_id = resolve_area_id(self, state, channel_id, guild_id).await?;
        if !matches!(kind, 1 | 2 | 9) {
            return Err(AppError::Other("OOPZ 仅支持发送文字与图片".into()));
        }
        let (api, cache, cred) = oopz_api_and_cache(state)?;
        let is_voice = cache.is_voice_channel(channel_id);
        let (msg_content, atts) = if kind == 2 {
            build_oopz_attachment(&cache, content)
        } else {
            (content.to_owned(), Vec::new())
        };
        let res = api
            .send_gim_message(&area_id, channel_id, is_voice, &msg_content, quote, &atts)
            .await;
        if matches!(res, Err(AppError::Unauthorized(_))) {
            expire_oopz(state, &cred.uid, &cred.signature);
        }
        let data = res?;
        let msg_id = str_field(&data, "messageId");
        let raw_ts = str_field(&data, "timestamp");
        cache.remember_message(
            &msg_id,
            CachedMessage {
                area_id: area_id.clone(),
                channel_id: channel_id.to_owned(),
                raw_timestamp: raw_ts.clone(),
                person: cred.uid,
                is_dm: false,
                target_uid: String::new(),
            },
        );
        let ts_ms = timestamp_to_ms(&raw_ts);
        Ok(json!({
            "id": msg_id,
            "msg_id": msg_id,
            "msg_timestamp": ts_ms,
            "raw_timestamp": raw_ts,
            "channel_id": channel_id,
            "guild_id": area_id,
            "platform": "oopz"
        }))
    }

    async fn update_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        content: &str,
        ctx: &MessageContext,
    ) -> AppResult<()> {
        let (api, cache, cred) = oopz_api_and_cache(state)?;
        let meta = resolve_message_meta(
            &api,
            &cache,
            msg_id,
            ctx,
            false,
            &cred.uid,
            MetaNeed {
                raw_ts: true,
                person: false,
            },
        )
        .await?;
        let is_voice = cache.is_voice_channel(&meta.channel);
        let res = api
            .edit_gim_message(
                &meta.area,
                &meta.channel,
                msg_id,
                &meta.raw_ts,
                content,
                is_voice,
            )
            .await;
        if matches!(res, Err(AppError::Unauthorized(_))) {
            expire_oopz(state, &cred.uid, &cred.signature);
        }
        res?;
        Ok(())
    }

    async fn delete_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        ctx: &MessageContext,
    ) -> AppResult<()> {
        let (api, cache, cred) = oopz_api_and_cache(state)?;
        let meta = resolve_message_meta(
            &api,
            &cache,
            msg_id,
            ctx,
            false,
            &cred.uid,
            MetaNeed {
                raw_ts: true,
                person: false,
            },
        )
        .await?;
        let is_voice = cache.is_voice_channel(&meta.channel);
        let res = api
            .recall_gim(&meta.area, &meta.channel, msg_id, &meta.raw_ts, is_voice)
            .await;
        if matches!(res, Err(AppError::Unauthorized(_))) {
            expire_oopz(state, &cred.uid, &cred.signature);
        }
        res?;
        Ok(())
    }

    async fn reaction(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        emoji: &str,
        add: bool,
        ctx: &MessageContext,
    ) -> AppResult<()> {
        let (api, cache, cred) = oopz_api_and_cache(state)?;
        let meta = resolve_message_meta(
            &api,
            &cache,
            msg_id,
            ctx,
            false,
            &cred.uid,
            MetaNeed {
                raw_ts: false,
                person: true,
            },
        )
        .await?;
        let is_voice = cache.is_voice_channel(&meta.channel);
        let anchor = resolve_anchor(&meta.person, &cred.uid);
        let res = api
            .gim_reaction(
                &meta.area,
                &meta.channel,
                msg_id,
                emoji,
                &anchor,
                add,
                is_voice,
            )
            .await;
        if matches!(res, Err(AppError::Unauthorized(_))) {
            expire_oopz(state, &cred.uid, &cred.signature);
        }
        res?;
        Ok(())
    }

    async fn mark_read(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        msg_id: &str,
        _time: i64,
        guild_id: Option<&str>,
    ) -> AppResult<Value> {
        let area_id = resolve_area_id(self, state, channel_id, guild_id).await?;
        let cid = channel_id.to_owned();
        let mid = msg_id.to_owned();
        with_oopz(state, move |api, _, cred| async move {
            api.save_read_status(&area_id, &cid, &cred.uid, &mid).await
        })
        .await
    }

    async fn unread(
        &self,
        state: &Mutex<AppState>,
        guild_ids: Option<&[String]>,
    ) -> AppResult<Vec<ChannelUnread>> {
        let (api, cache, cred) = oopz_api_and_cache(state)?;
        let areas = if let Some(ids) = guild_ids.filter(|g| !g.is_empty()) {
            ids.to_vec()
        } else {
            let cached = cache.areas();
            if cached.is_empty() {
                let _ = self.guilds(state).await?;
                cache.areas()
            } else {
                cached
            }
        };
        if areas.is_empty() {
            return Ok(Vec::new());
        }
        let (unread_res, mention_res) =
            tokio::join!(api.areas_unread(&areas), api.areas_mention_unread(&areas));
        if matches!(unread_res, Err(AppError::Unauthorized(_)))
            || matches!(mention_res, Err(AppError::Unauthorized(_)))
        {
            expire_oopz(state, &cred.uid, &cred.signature);
        }
        let unread_val = unread_res?;
        let mention_val = mention_res.unwrap_or(Value::Null);
        let mut mention_counts: HashMap<String, (u32, i64)> = HashMap::new();
        if let Some(map) = mention_val.get("mentionUnReads").and_then(Value::as_object) {
            for rows in map.values().filter_map(Value::as_array) {
                for r in rows {
                    let cid = str_field(r, "channel");
                    if cid.is_empty() {
                        continue;
                    }
                    let count = int_field(r, "count")
                        .and_then(|n| u32::try_from(n).ok())
                        .unwrap_or(0);
                    let read_at = timestamp_to_ms(&str_field(r, "hasReadTime"));
                    mention_counts.insert(cid, (count, read_at));
                }
            }
        }
        let mut out = Vec::new();
        if let Some(map) = unread_val.get("unReads").and_then(Value::as_object) {
            for (area, rows_val) in map {
                let Some(rows) = rows_val.as_array() else {
                    continue;
                };
                for r in rows {
                    let cid = str_field(r, "channel");
                    if cid.is_empty() {
                        continue;
                    }
                    let count = int_field(r, "count").unwrap_or(0);
                    let (mentions, read_at) = mention_counts.get(&cid).copied().unwrap_or((0, 0));
                    out.push(ChannelUnread {
                        guild_id: area.clone(),
                        channel_id: cid,
                        unread: count > 0,
                        mentions,
                        read_at,
                    });
                }
            }
        }
        Ok(out)
    }

    async fn conversations(&self, state: &Mutex<AppState>) -> AppResult<Value> {
        let page = self.dm_chats(state, 1).await?;
        let list: Vec<Value> = page
            .items
            .into_iter()
            .filter(|c| c.unread > 0)
            .map(|c| {
                json!({
                    "code": c.code,
                    "user_id": c.target.id,
                    "unread": c.unread,
                    "last_read_time": c.read_at,
                    "latest_msg_time": c.latest_at
                })
            })
            .collect();
        Ok(Value::Array(list))
    }

    async fn dm_chats(&self, state: &Mutex<AppState>, _page: u32) -> AppResult<DmPage> {
        let (api, cache, cred) = oopz_api_and_cache(state)?;
        let res = api.dm_sessions().await;
        if matches!(res, Err(AppError::Unauthorized(_))) {
            expire_oopz(state, &cred.uid, &cred.signature);
        }
        let data = res?;
        let rows = data
            .get("sessions")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        let missing_uids: Vec<String> = rows
            .iter()
            .filter_map(|r| {
                let uid = str_field(r, "uid");
                (!uid.is_empty() && cache.person(&uid).is_none()).then_some(uid)
            })
            .collect();
        if !missing_uids.is_empty()
            && let Ok(p) = api.person_infos(&missing_uids).await
        {
            let map = build_person_map(Some(p));
            cache_person_map(&cache, &map, &HashMap::new());
        }
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let code = str_field(row, "sessionId");
            let uid = str_field(row, "uid");
            if code.is_empty() || uid.is_empty() {
                continue;
            }
            cache.remember_dm_target(&code, &uid);
            let person = cache.person(&uid);
            let msg = row.get("message").unwrap_or(&Value::Null);
            let latest_at = int_field(row, "lastTime").unwrap_or(0);
            let unread = int_field(row, "unReadCount")
                .and_then(|n| u64::try_from(n).ok())
                .unwrap_or(0);
            let preview = format_dm_preview(msg);
            items.push(DmChat {
                code,
                target: DmUser {
                    id: uid.clone(),
                    username: person
                        .as_ref()
                        .map_or_else(|| uid.chars().take(8).collect(), |p| p.name.clone()),
                    nickname: person.as_ref().map(|p| p.name.clone()).unwrap_or_default(),
                    identify_num: person.as_ref().map(|p| p.pid.clone()).unwrap_or_default(),
                    avatar: person.map(|p| p.avatar).unwrap_or_default(),
                    online: true,
                    bot: false,
                    system: false,
                },
                preview,
                latest_at,
                read_at: 0,
                unread,
            });
        }
        items.sort_by_key(|c| std::cmp::Reverse(c.latest_at));
        let total = u64::try_from(items.len()).unwrap_or(0);
        Ok(DmPage {
            items,
            page: 1,
            page_total: 1,
            total,
        })
    }

    async fn open_dm(&self, state: &Mutex<AppState>, user_id: &str) -> AppResult<DmChat> {
        let uid = user_id.to_owned();
        let (api, cache, cred) = oopz_api_and_cache(state)?;
        let res = api.open_dm(&uid).await;
        if matches!(res, Err(AppError::Unauthorized(_))) {
            expire_oopz(state, &cred.uid, &cred.signature);
        }
        let data = res?;
        let code = str_field(&data, "sessionId");
        if code.is_empty() {
            return Err(AppError::Format("创建 OOPZ 私信会话缺少 sessionId".into()));
        }
        let peer_uid = {
            let u = str_field(&data, "uid");
            if u.is_empty() { uid } else { u }
        };
        cache.remember_dm_target(&code, &peer_uid);
        let name = str_field(&data, "name");
        let avatar = str_field(&data, "avatar");
        let pid = str_field(&data, "pid");
        if !name.is_empty() {
            cache.remember_person(CachedPerson {
                uid: peer_uid.clone(),
                pid: pid.clone(),
                common_id: pid.clone(),
                name: name.clone(),
                avatar: avatar.clone(),
            });
        }
        let cached = cache.person(&peer_uid);
        Ok(DmChat {
            code,
            target: DmUser {
                id: peer_uid.clone(),
                username: if name.is_empty() {
                    cached
                        .as_ref()
                        .map_or_else(|| peer_uid.chars().take(8).collect(), |p| p.name.clone())
                } else {
                    name.clone()
                },
                nickname: name,
                identify_num: if pid.is_empty() {
                    cached.as_ref().map(|p| p.pid.clone()).unwrap_or_default()
                } else {
                    pid
                },
                avatar: if avatar.is_empty() {
                    cached.map(|p| p.avatar).unwrap_or_default()
                } else {
                    avatar
                },
                online: true,
                bot: false,
                system: false,
            },
            preview: String::new(),
            latest_at: 0,
            read_at: 0,
            unread: 0,
        })
    }

    async fn dm_messages(
        &self,
        state: &Mutex<AppState>,
        chat_code: &str,
        before: Option<&str>,
    ) -> AppResult<History> {
        let code = chat_code.to_owned();
        let before = before.map(str::to_owned);
        let (api, cache, self_uid, data) = with_oopz(state, move |api, cache, cred| async move {
            let data = api
                .messages_before("", &code, 50, before.as_deref())
                .await?;
            Ok((api, cache, cred.uid, data))
        })
        .await?;
        let items = hydrate_message_rows(&api, &cache, "", chat_code, true, &self_uid, &data).await;
        let end = items.len() < 50;
        Ok(History { items, end })
    }

    async fn mark_dm_read(
        &self,
        state: &Mutex<AppState>,
        chat_code: &str,
        msg_id: &str,
        _time: i64,
    ) -> AppResult<()> {
        let code = chat_code.to_owned();
        let mid = msg_id.to_owned();
        with_oopz(state, move |api, _, cred| async move {
            api.save_read_status("", &code, &cred.uid, &mid).await?;
            Ok(())
        })
        .await
    }

    async fn send_direct(
        &self,
        state: &Mutex<AppState>,
        user_id: &str,
        kind: u8,
        content: &str,
        quote: Option<&str>,
        chat_code: Option<&str>,
    ) -> AppResult<DmSent> {
        if !matches!(kind, 1 | 2 | 9) {
            return Err(AppError::Other("OOPZ 仅支持发送文字与图片".into()));
        }
        let session_id = if let Some(c) = chat_code.filter(|s| !s.is_empty()) {
            c.to_owned()
        } else {
            self.open_dm(state, user_id).await?.code
        };
        let (api, cache, cred) = oopz_api_and_cache(state)?;
        cache.remember_dm_target(&session_id, user_id);
        let (msg_content, atts) = if kind == 2 {
            build_oopz_attachment(&cache, content)
        } else {
            (content.to_owned(), Vec::new())
        };
        let res = api
            .send_im_message(&session_id, user_id, &msg_content, quote, &atts)
            .await;
        if matches!(res, Err(AppError::Unauthorized(_))) {
            expire_oopz(state, &cred.uid, &cred.signature);
        }
        let data = res?;
        let id = str_field(&data, "messageId");
        let raw_ts = str_field(&data, "timestamp");
        cache.remember_message(
            &id,
            CachedMessage {
                area_id: String::new(),
                channel_id: session_id.clone(),
                raw_timestamp: raw_ts.clone(),
                person: cred.uid,
                is_dm: true,
                target_uid: user_id.to_owned(),
            },
        );
        Ok(DmSent {
            id,
            code: session_id,
            create_at: timestamp_to_ms(&raw_ts),
            raw_timestamp: raw_ts,
        })
    }

    async fn update_dm_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        content: &str,
        ctx: &MessageContext,
    ) -> AppResult<()> {
        let (api, cache, cred) = oopz_api_and_cache(state)?;
        let meta = resolve_message_meta(
            &api,
            &cache,
            msg_id,
            ctx,
            true,
            &cred.uid,
            MetaNeed {
                raw_ts: true,
                person: false,
            },
        )
        .await?;
        let res = api
            .edit_im_message(
                &meta.channel,
                &meta.target_uid,
                msg_id,
                &meta.raw_ts,
                content,
            )
            .await;
        if matches!(res, Err(AppError::Unauthorized(_))) {
            expire_oopz(state, &cred.uid, &cred.signature);
        }
        res?;
        Ok(())
    }

    async fn delete_dm_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        ctx: &MessageContext,
    ) -> AppResult<()> {
        let (api, cache, cred) = oopz_api_and_cache(state)?;
        let meta = resolve_message_meta(
            &api,
            &cache,
            msg_id,
            ctx,
            true,
            &cred.uid,
            MetaNeed {
                raw_ts: true,
                person: false,
            },
        )
        .await?;
        let res = api
            .recall_im(&meta.channel, &meta.target_uid, msg_id, &meta.raw_ts)
            .await;
        if matches!(res, Err(AppError::Unauthorized(_))) {
            expire_oopz(state, &cred.uid, &cred.signature);
        }
        res?;
        Ok(())
    }

    async fn dm_reaction(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        emoji: &str,
        add: bool,
        ctx: &MessageContext,
    ) -> AppResult<()> {
        let (api, cache, cred) = oopz_api_and_cache(state)?;
        let meta = resolve_message_meta(
            &api,
            &cache,
            msg_id,
            ctx,
            true,
            &cred.uid,
            MetaNeed {
                raw_ts: false,
                person: true,
            },
        )
        .await?;
        let anchor = resolve_anchor(&meta.person, &cred.uid);
        let res = api
            .im_reaction(&meta.channel, &meta.target_uid, &anchor, msg_id, emoji, add)
            .await;
        if matches!(res, Err(AppError::Unauthorized(_))) {
            expire_oopz(state, &cred.uid, &cred.signature);
        }
        res?;
        Ok(())
    }

    async fn upload(
        &self,
        state: &Mutex<AppState>,
        name: String,
        bytes: Vec<u8>,
        progress: UploadProgress,
    ) -> AppResult<Asset> {
        let (api, cache, cred) = oopz_api_and_cache(state)?;
        let res = api.upload_cos_image(name, bytes, progress).await;
        if matches!(res, Err(AppError::Unauthorized(_))) {
            expire_oopz(state, &cred.uid, &cred.signature);
        }
        let asset = res?;
        cache.remember_upload(asset.clone());
        Ok(asset)
    }

    async fn start_gateway(&self, app: AppHandle, state: &Mutex<AppState>) -> AppResult<()> {
        let (api, cache, cred) = oopz_api_and_cache(state)?;
        let uid = cred.uid;
        let signature = cred.signature;
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let wake = std::sync::Arc::new(tokio::sync::Notify::new());
        let generation = {
            let mut s = lock(state)?;
            if let Some(old) = s.oopz_gateway_stop.replace(stop_tx) {
                let _ = old.send(true);
            }
            s.oopz_gateway_wake = Some(wake.clone());
            s.oopz_gateway_gen += 1;
            s.oopz_gateway_gen
        };
        let current = {
            let app = app.clone();
            let uid = uid.clone();
            let signature = signature.clone();
            move || {
                app.state::<Mutex<AppState>>().lock().is_ok_and(|s| {
                    s.oopz
                        .as_ref()
                        .is_some_and(|o| o.cred.uid == uid && o.cred.signature == signature)
                        && s.oopz_gateway_gen == generation
                })
            }
        };
        crate::oopz::gateway::spawn(api, cache, stop_rx, wake, move |ev| {
            let r = match ev {
                GatewayEvent::Ready { kind, .. } => {
                    if !current() {
                        return;
                    }
                    if kind != ReadyKind::New {
                        wake_voice(&app, Platform::Oopz);
                    }
                    app.emit(
                        "gateway://status",
                        GatewayStatus::Ready {
                            platform: Platform::Oopz,
                            kind,
                        },
                    )
                }
                GatewayEvent::Event(v) => {
                    if !current() {
                        return;
                    }
                    app.emit("gateway://event", v)
                }
                GatewayEvent::Disconnected { reason, retry_in } => {
                    if !current() {
                        return;
                    }
                    let retry_in_ms = u64::try_from(retry_in.as_millis()).unwrap_or(u64::MAX);
                    app.emit(
                        "gateway://status",
                        GatewayStatus::Disconnected {
                            platform: Platform::Oopz,
                            reason,
                            retry_in_ms,
                        },
                    )
                }
                GatewayEvent::Expired(message) => {
                    if !expire_oopz(&app.state::<Mutex<AppState>>(), &uid, &signature) {
                        return;
                    }
                    stop_voice_for(&app, Some(Platform::Oopz));
                    emit_session_expired(&app, Platform::Oopz, message)
                }
            };
            if let Err(e) = r {
                log::warn!("事件广播失败：{e}");
            }
        });
        Ok(())
    }

    async fn golive_allowed(&self, state: &Mutex<AppState>) -> AppResult<bool> {
        lock(state)?.oopz.as_ref().ok_or(AppError::NotLoggedIn)?;
        Ok(true)
    }

    async fn prepare_voice_join(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
    ) -> AppResult<PreparedVoice> {
        let area_id = resolve_area_id(self, state, channel_id, None).await?;
        let (api, cache, cred) = oopz_api_and_cache(state)?;
        let signature = cred.signature.clone();
        let profile = oopz_self_detail(state, &api, &cred).await?;
        cache.remember_person(CachedPerson {
            uid: profile.uid.clone(),
            pid: profile.pid.clone(),
            common_id: profile.pid.clone(),
            name: profile.name.clone(),
            avatar: profile.avatar.clone(),
        });
        Ok(Box::new(OopzVoiceStarter {
            ctx: OopzVoiceContext {
                api,
                cache,
                area_id,
                channel_id: channel_id.to_owned(),
                self_uid: profile.uid,
                self_pid: profile.pid,
                self_name: profile.name,
                self_avatar: profile.avatar,
            },
            signature,
        }))
    }

    fn capture_account_guard(&self, state: &Mutex<AppState>) -> AppResult<AccountGuard> {
        let s = lock(state)?;
        let cred = &s.oopz.as_ref().ok_or(AppError::NotLoggedIn)?.cred;
        Ok(Box::new(OopzAccountGuard {
            uid: cred.uid.clone(),
            signature: cred.signature.clone(),
        }))
    }

    fn prefetch_denoise_license(&self, _state: &Mutex<AppState>, _mode: Mode) {}

    async fn ensure_denoise_license(&self, _state: &Mutex<AppState>, mode: Mode) -> AppResult<()> {
        if mode == Mode::Rnnoise {
            return Ok(());
        }
        Err(oopz_unavailable())
    }

    #[cfg(windows)]
    async fn prepare_share(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
    ) -> AppResult<PreparedShare> {
        let area_id = resolve_area_id(self, state, channel_id, None).await?;
        let (api, cache, cred) = oopz_api_and_cache(state)?;
        let profile = oopz_self_detail(state, &api, &cred).await?;
        let signaling = OopzShareSignaling::new(api, cache, area_id, profile.pid);
        Ok(PreparedShare {
            user_id: cred.uid,
            vendor: Vendor::Agora,
            signaling: Arc::new(signaling),
        })
    }

    #[cfg(windows)]
    async fn prepare_watch(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
    ) -> AppResult<PreparedWatch> {
        let area_id = resolve_area_id(self, state, channel_id, None).await?;
        let (api, cache, cred) = oopz_api_and_cache(state)?;
        let profile = oopz_self_detail(state, &api, &cred).await?;
        let signaling = OopzShareSignaling::new(api, cache, area_id, profile.pid);
        Ok(PreparedWatch {
            user_id: cred.uid,
            vendor: Some(Vendor::Agora),
            signaling: Arc::new(signaling),
        })
    }

    async fn guild_mute(
        &self,
        state: &Mutex<AppState>,
        guild_id: &str,
        user_id: &str,
        kind: MuteKind,
        on: bool,
    ) -> AppResult<()> {
        if kind == MuteKind::Deafen {
            return Err(AppError::Other("OOPZ 暂不支持服务端关闭听筒".into()));
        }
        let area = guild_id.to_owned();
        let target = user_id.to_owned();
        with_oopz(state, move |api, _, _| async move {
            if !on {
                api.recover_voice(&area, &target).await?;
                return Ok(());
            }
            let choices = api.disable_voice_selector().await?;
            let interval_id = choices
                .as_array()
                .and_then(|arr| {
                    arr.iter()
                        .find(|c| int_field(c, "seconds") == Some(60))
                        .or_else(|| arr.first())
                })
                .map(|c| str_field(c, "id"))
                .filter(|s| !s.is_empty())
                .ok_or_else(|| AppError::Format("禁麦时长选项为空".into()))?;
            api.disable_voice(&area, &target, &interval_id).await?;
            Ok(())
        })
        .await
    }

    async fn guild_mutes(&self, state: &Mutex<AppState>, guild_id: &str) -> AppResult<GuildMutes> {
        let area = guild_id.to_owned();
        with_oopz(state, move |api, _, cred| async move {
            let info = api.area_info(&area).await?;
            let until = int_field(&info, "disableVoiceTo").unwrap_or(0);
            let mute = if until > now_millis() {
                vec![cred.uid]
            } else {
                Vec::new()
            };
            Ok(GuildMutes {
                mute,
                deafen: Vec::new(),
            })
        })
        .await
    }

    async fn voice_kick(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        user_id: &str,
        guild_id: Option<&str>,
    ) -> AppResult<()> {
        let area_id = resolve_area_id(self, state, channel_id, guild_id).await?;
        let cid = channel_id.to_owned();
        let uid = user_id.to_owned();
        with_oopz_api(state, move |api| async move {
            api.remove_from_channel(&area_id, &cid, &uid).await?;
            Ok(())
        })
        .await
    }

    async fn voice_move(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        user_id: &str,
        from_channel_id: Option<&str>,
        guild_id: Option<&str>,
    ) -> AppResult<()> {
        let area_id = resolve_area_id(self, state, channel_id, guild_id).await?;
        let mut from_channel = from_channel_id
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                lock(state)
                    .ok()
                    .and_then(|s| s.oopz_cache.voice_location(user_id))
                    .map(|(_, cid)| cid)
            });
        if from_channel.is_none() {
            let list = self.channels(state, &area_id).await?;
            from_channel = list
                .into_iter()
                .find(|c| c.kind == ChannelKind::Voice && c.users.iter().any(|u| u.id == user_id))
                .map(|c| c.id);
        }
        let from =
            from_channel.ok_or_else(|| AppError::Other("未找到成员当前所在语音频道".into()))?;
        let to = channel_id.to_owned();
        let target = user_id.to_owned();
        with_oopz_api(state, move |api| async move {
            api.drag_into(&area_id, &from, &to, &target).await?;
            Ok(())
        })
        .await
    }

    async fn guild_kick(
        &self,
        _state: &Mutex<AppState>,
        _guild_id: &str,
        _user_id: &str,
    ) -> AppResult<()> {
        Err(AppError::Other("OOPZ 暂不支持踢出服务器".into()))
    }

    async fn guild_ban(
        &self,
        _state: &Mutex<AppState>,
        _guild_id: &str,
        _user_id: &str,
    ) -> AppResult<()> {
        Err(AppError::Other("OOPZ 暂不支持封禁成员".into()))
    }

    fn system_sound_file(&self, name: &str) -> Option<PathBuf> {
        crate::audio::effect::system_file(name)
    }

    async fn item_sound_file(&self, _item: u64) -> AppResult<Option<PathBuf>> {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn dm_preview_renders_image_label_for_text_type_image_messages() {
        assert_eq!(
            format_dm_preview(&json!({
                "type": "TEXT",
                "content": "![IMAGEw16h16](file-key-1)"
            })),
            "[图片]"
        );
        assert_eq!(
            format_dm_preview(&json!({
                "type": "TEXT",
                "content": "caption",
                "attachments": [{ "attachmentType": "IMAGE", "url": "https://cdn.oopz.cn/a.png" }]
            })),
            "[图片]"
        );
        assert_eq!(
            format_dm_preview(&json!({ "type": "IMAGE", "content": "" })),
            "[图片]"
        );
        assert_eq!(
            format_dm_preview(&json!({ "type": "TEXT", "content": "plain hello" })),
            "plain hello"
        );
        assert_eq!(
            format_dm_preview(&json!({ "type": "VIDEO", "content": "" })),
            "[视频]"
        );
    }

    async fn read_test_http_request(sock: &mut tokio::net::TcpStream) -> (String, String) {
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let header_end = loop {
            let n = sock.read(&mut tmp).await.unwrap();
            if n == 0 {
                break buf.len();
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
        };
        let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
        let path = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .unwrap_or("")
            .to_owned();
        let content_len = head
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("content-length")
                    .then(|| v.trim().parse::<usize>().ok())
                    .flatten()
            })
            .unwrap_or(0);
        while buf.len() < header_end + content_len {
            let n = sock.read(&mut tmp).await.unwrap();
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        let body = String::from_utf8_lossy(&buf[header_end..header_end + content_len]).to_string();
        (path, body)
    }

    fn mock_hydrate_response(path: &str, url: &str, idx: usize) -> String {
        if path.contains("messageBefore") {
            json!({
                "status": true,
                "code": "200",
                "data": {
                    "messages": [{
                        "messageId": "dm-fallback",
                        "channel": "dm-s1",
                        "person": "other-uid",
                        "target": "me-uid",
                        "timestamp": "1794813653660409"
                    }]
                }
            })
            .to_string()
        } else if path.contains("gimReactions") || path.contains("imReactions") {
            r#"{"status":true,"code":"200","data":[]}"#.to_owned()
        } else if path.contains("gimMessageDetails") || path.contains("imMessageDetails") {
            json!({
                "status": true,
                "code": "200",
                "data": {
                    "images": [{
                        "messageId": "m-img",
                        "rawImage": {
                            "fileKey": "k1",
                            "url": url,
                            "width": 16,
                            "height": 16,
                            "fileSize": 454,
                            "displayName": "hydrated.png",
                            "attachmentType": "IMAGE"
                        }
                    }]
                }
            })
            .to_string()
        } else {
            format!(r#"{{"status":true,"code":"200","data":{{"idx":{idx}}}}}"#)
        }
    }

    #[tokio::test]
    async fn hydrate_message_rows_fetches_text_image_details_and_resolves_dm_peer() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, String)>::new()));
        let sink = requests.clone();
        let url = "https://cdn.oopz.cn/img/hydrated.png";
        let server = tokio::spawn(async move {
            for idx in 0..3 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let (path, body) = read_test_http_request(&mut sock).await;
                sink.lock().unwrap().push((path.clone(), body));
                let resp_json = mock_hydrate_response(&path, url, idx);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_json.len(),
                    resp_json
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });

        let api = OopzApi::with_base_url_for_test(
            format!("http://{addr}"),
            "dev-abc".into(),
            Some(("me-uid".into(), "sig-1".into())),
        )
        .unwrap();
        let cache = OopzCache::default();
        cache.remember_person(CachedPerson {
            uid: "other-uid".into(),
            pid: "100".into(),
            common_id: "100".into(),
            name: "Other".into(),
            avatar: String::new(),
        });
        let raw_data = json!({
            "messages": [{
                "messageId": "m-img",
                "area": "a1",
                "channel": "c1",
                "person": "other-uid",
                "timestamp": "1794813653660402",
                "type": "TEXT",
                "content": "![IMAGEw16h16](k1)",
                "attachments": []
            }]
        });
        let items =
            hydrate_message_rows(&api, &cache, "a1", "c1", false, "me-uid", &raw_data).await;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["type"], 2);
        assert_eq!(items[0]["content"], url);
        assert_eq!(items[0]["attachments"]["type"], "image");

        let meta_ctx = MessageContext {
            channel_id: Some("dm-s1".into()),
            ..MessageContext::default()
        };
        let meta = resolve_message_meta(
            &api,
            &cache,
            "dm-fallback",
            &meta_ctx,
            true,
            "me-uid",
            MetaNeed {
                raw_ts: true,
                person: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(meta.raw_ts, "1794813653660409");
        assert_eq!(meta.target_uid, "other-uid");
        assert_eq!(meta.person, "other-uid");
        assert_eq!(
            cache.message_meta("dm-fallback").map(|m| m.person),
            Some("other-uid".into())
        );
        assert_eq!(resolve_anchor(&meta.person, "me-uid"), "other-uid");

        server.await.unwrap();
        let reqs = requests.lock().unwrap();
        let details_req = reqs
            .iter()
            .find(|(p, _)| p == "/im/session/v1/gimMessageDetails")
            .unwrap();
        let details_body: Value = serde_json::from_str(&details_req.1).unwrap();
        assert_eq!(details_body[0]["messageId"], "m-img");
        assert_eq!(details_body[0]["type"], "IMAGE");
    }

    #[tokio::test]
    async fn resolve_message_meta_captures_uncached_channel_author_person_and_skips_when_cached() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let sink = requests.clone();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let (path, _) = read_test_http_request(&mut sock).await;
            sink.lock().unwrap().push(path);
            let resp_json = json!({
                "status": true,
                "code": "200",
                "data": {
                    "messages": [{
                        "messageId": "m-chan",
                        "area": "a1",
                        "channel": "c1",
                        "person": "author-uid",
                        "timestamp": "1794813653660999"
                    }]
                }
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_json.len(),
                resp_json
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        });

        let api = OopzApi::with_base_url_for_test(
            format!("http://{addr}"),
            "dev-abc".into(),
            Some(("me-uid".into(), "sig-1".into())),
        )
        .unwrap();
        let cache = OopzCache::default();
        let ctx = MessageContext {
            guild_id: Some("a1".into()),
            channel_id: Some("c1".into()),
            ..MessageContext::default()
        };
        let meta = resolve_message_meta(
            &api,
            &cache,
            "m-chan",
            &ctx,
            false,
            "me-uid",
            MetaNeed {
                raw_ts: false,
                person: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(meta.person, "author-uid");
        assert_eq!(resolve_anchor(&meta.person, "me-uid"), "author-uid");
        let cached = cache.message_meta("m-chan").unwrap();
        assert_eq!(cached.person, "author-uid");
        assert_eq!(cached.raw_timestamp, "1794813653660999");

        let meta_cached = resolve_message_meta(
            &api,
            &cache,
            "m-chan",
            &ctx,
            false,
            "me-uid",
            MetaNeed {
                raw_ts: false,
                person: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(meta_cached.person, "author-uid");

        server.await.unwrap();
        assert_eq!(requests.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn oopz_self_detail_expires_session_on_unauthorized() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let _ = read_test_http_request(&mut sock).await;
            let body = r#"{"status":false,"code":"401","message":"expired"}"#;
            let resp = format!(
                "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        });

        let cred = OopzCredential {
            uid: "u-exp".into(),
            signature: "sig-exp".into(),
            device_id: "dev-abc".into(),
            ..Default::default()
        };
        let state = Mutex::new(AppState {
            oopz: Some(crate::oopz::auth::OopzSession { cred: cred.clone() }),
            active_platform: Some(Platform::Oopz),
            ..AppState::default()
        });
        let api = OopzApi::with_base_url_for_test(
            format!("http://{addr}"),
            "dev-abc".into(),
            Some((cred.uid.clone(), cred.signature.clone())),
        )
        .unwrap();

        let err = oopz_self_detail(&state, &api, &cred).await.unwrap_err();
        assert!(matches!(err, AppError::Unauthorized(_)));
        assert!(state.lock().unwrap().oopz.is_none());
        server.await.unwrap();
    }
}
