use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::super::{Channel, ChannelKind, GuildAccess, LiveInfo, Overwrite, Role, VoiceUser};
use crate::error::{AppError, AppResult};
use crate::oopz::cache::{CachedPerson, OopzCache};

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

pub(super) fn str_field(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

pub(super) fn int_field(v: &Value, key: &str) -> Option<i64> {
    match v.get(key)? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

pub(super) fn bool_field(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

pub(super) fn parse_person_flags(v: &Value) -> (bool, bool) {
    let person_type = str_field(v, "personType");
    let bot = bool_field(v, "isRobot") || person_type.eq_ignore_ascii_case("ROBOT");
    let system = person_type.eq_ignore_ascii_case("SERVICE");
    (bot, system)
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

pub(super) fn parse_subscribed_areas(data: &Value) -> AppResult<Value> {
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

pub(super) fn parse_area_access(area_id: &str, data: &Value) -> AppResult<GuildAccess> {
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

pub(super) fn parse_area_channels(data: &Value) -> AppResult<(Vec<Channel>, Vec<String>)> {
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

pub(super) struct PersonSummary {
    pub(super) name: String,
    pub(super) pid: String,
    pub(super) common_id: String,
    pub(super) avatar: String,
    pub(super) bot: bool,
    pub(super) system: bool,
}

pub(super) fn build_person_map(data: Option<Value>) -> HashMap<String, PersonSummary> {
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
        let (bot, system) = parse_person_flags(&p);
        map.insert(
            uid,
            PersonSummary {
                name: str_field(&p, "name"),
                pid,
                common_id,
                avatar: str_field(&p, "avatar"),
                bot,
                system,
            },
        );
    }
    map
}

pub(super) fn build_nickname_map(data: Option<Value>) -> HashMap<String, String> {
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

pub(super) fn attach_voice_users(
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

pub(super) fn cache_person_map(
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
            bot: p.bot,
            system: p.system,
        });
    }
}
