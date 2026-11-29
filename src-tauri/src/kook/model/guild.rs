use std::collections::BTreeMap;

use serde_json::Value;

use super::{
    GuildAccess, LiveInfo, Member, MemberPage, Role, RoleKind, VoiceUser, bits_of, id_of, int_of,
    is_mobile_os, kind_name,
};
use crate::platform::types::{ActivityKind, MemberActivity};

impl LiveInfo {
    #[must_use]
    pub fn from_raw(v: Option<&Value>) -> Option<Self> {
        let v = v?;
        if !v.get("in_live").and_then(Value::as_bool).unwrap_or(false) {
            return None;
        }
        let n = |k: &str| {
            v.get(k)
                .and_then(Value::as_u64)
                .and_then(|x| u32::try_from(x).ok())
                .unwrap_or(0)
        };
        Some(Self {
            resolution: n("resolution"),
            frame_rate: n("frame_rate"),
            start_time: v
                .get("live_start_time")
                .and_then(Value::as_i64)
                .unwrap_or(0),
            audience_count: n("audience_count"),
            audience_limit: n("audience_limit"),
        })
    }
}

impl VoiceUser {
    #[must_use]
    pub fn from_raw(v: &Value) -> Option<Self> {
        let s = |k: &str| {
            v.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        Some(Self {
            id: id_of(v.get("id"))?,
            username: s("username"),
            nickname: s("nickname"),
            identify_num: s("identify_num"),
            avatar: s("avatar"),
            live: LiveInfo::from_raw(v.get("live_info")),
            pid: String::new(),
            common_id: String::new(),
        })
    }
}

impl GuildAccess {
    #[allow(clippy::missing_errors_doc)]
    pub fn from_raw(v: &Value) -> Result<Self, String> {
        let Value::Object(_) = v else {
            return Err(format!("服务器信息格式异常：{}", kind_name(v)));
        };
        let Some(Value::Array(roles)) = v.get("roles") else {
            return Err("服务器信息缺少 roles".into());
        };
        let roles = roles
            .iter()
            .filter_map(|r| {
                let id = int_of(r.get("role_id"))?;
                let position = int_of(r.get("position")).unwrap_or(0);
                let (kind, rank) = if id == 0 {
                    (RoleKind::Everyone, i64::MIN)
                } else {
                    (RoleKind::Custom, position.saturating_neg())
                };
                Some(Role {
                    id,
                    name: r
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    color: int_of(r.get("color"))
                        .and_then(|n| u32::try_from(n).ok())
                        .unwrap_or(0),
                    position,
                    hoist: int_of(r.get("hoist")).unwrap_or(0) != 0,
                    permissions: bits_of(r.get("permissions")),
                    kind,
                    rank,
                })
            })
            .collect();
        Ok(Self {
            guild_id: id_of(v.get("id")).unwrap_or_default(),
            owner_id: id_of(v.get("user_id")).unwrap_or_default(),
            master: v.get("is_master").and_then(Value::as_bool).unwrap_or(false),
            my_roles: v
                .get("my_roles")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| int_of(Some(x))).collect())
                .unwrap_or_default(),
            roles,
            private_channels: Vec::new(),
            default_channel_id: String::new(),
            everyone_role_id: 0,
            owner_role_id: None,
            privilege_keys: Vec::new(),
            system_group_id: String::new(),
        })
    }
}

fn kook_activity(v: &Value) -> Option<MemberActivity> {
    if let Some(game) = v.get("game").filter(|g| g.is_object())
        && game.get("hidden").and_then(Value::as_bool) != Some(true)
    {
        let name = game
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(name) = name {
            let kind = if int_of(game.get("game_type")) == Some(6) {
                ActivityKind::Application
            } else {
                ActivityKind::Game
            };
            return Some(MemberActivity {
                kind,
                name: name.to_owned(),
                detail: String::new(),
            });
        }
    }
    if let Some(music) = v.get("music").filter(|m| m.is_object()) {
        let name = music
            .get("music_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(name) = name {
            let detail = music
                .get("singer")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default()
                .to_owned();
            return Some(MemberActivity {
                kind: ActivityKind::Music,
                name: name.to_owned(),
                detail,
            });
        }
    }
    None
}

fn parse_hoist_info(v: Option<&Value>) -> (Option<i64>, String) {
    let Some(obj) = v.filter(|x| x.is_object()) else {
        return (None, String::new());
    };
    let Some(role_id) = int_of(obj.get("role_id")).filter(|&id| id != 0) else {
        return (None, String::new());
    };
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_owned();
    (Some(role_id), name)
}

impl Member {
    #[must_use]
    pub fn from_raw(v: &Value) -> Option<Self> {
        let s = |k: &str| {
            v.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let online = v.get("online").and_then(Value::as_bool).unwrap_or(false);
        let mobile_online = online && is_mobile_os(&s("os"));
        let (hoist_role_id, hoist_role_name) = if online {
            parse_hoist_info(v.get("hoist_info"))
        } else {
            (None, String::new())
        };
        Some(Self {
            id: id_of(v.get("id"))?,
            username: s("username"),
            nickname: s("nickname"),
            identify_num: s("identify_num"),
            avatar: s("avatar"),
            online,
            mobile_online,
            bot: v.get("bot").and_then(Value::as_bool).unwrap_or(false),
            roles: v
                .get("roles")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| int_of(Some(x))).collect())
                .unwrap_or_default(),
            color: int_of(v.get("color"))
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0),
            pid: String::new(),
            common_id: String::new(),
            activity: online.then(|| kook_activity(v)).flatten(),
            hoist_role_id,
            hoist_role_name,
        })
    }
}

impl MemberPage {
    #[allow(clippy::missing_errors_doc)]
    pub fn from_raw(data: &Value) -> Result<Self, String> {
        let num = |v: Option<&Value>| int_of(v).and_then(|n| u64::try_from(n).ok()).unwrap_or(0);
        if let Some(Value::Array(items)) = data.get("data") {
            let items: Vec<Member> = items.iter().filter_map(Member::from_raw).collect();
            let raw_total = num(data.get("user_count").or_else(|| data.get("count")));
            let online = num(data.get("online_count"));
            let offline = data
                .get("offline_count")
                .map_or_else(|| raw_total.saturating_sub(online), |v| num(Some(v)));
            let total = if raw_total > 0 {
                raw_total
            } else {
                online
                    .saturating_add(offline)
                    .max(u64::try_from(items.len()).unwrap_or(0))
            };
            let page = u32::try_from(num(data.get("page"))).unwrap_or(1).max(1);
            let page_total = u32::try_from(total.div_ceil(50)).unwrap_or(u32::MAX).max(1);
            return Ok(Self {
                items,
                page,
                page_total,
                total,
                online,
                offline,
                group_counts: BTreeMap::new(),
            });
        }
        let Some(Value::Array(items)) = data.get("items") else {
            return Err(format!("成员列表格式异常：{}", kind_name(data)));
        };
        let meta = data.get("meta");
        let items: Vec<Member> = items.iter().filter_map(Member::from_raw).collect();
        let total = num(meta.and_then(|m| m.get("total")));
        let online = num(data.get("online_count"));
        Ok(Self {
            page: u32::try_from(num(meta.and_then(|m| m.get("page"))))
                .unwrap_or(1)
                .max(1),
            page_total: u32::try_from(num(meta.and_then(|m| m.get("page_total")))).unwrap_or(1),
            total,
            online,
            offline: data
                .get("offline_count")
                .map_or_else(|| total.saturating_sub(online), |v| num(Some(v))),
            items,
            group_counts: BTreeMap::new(),
        })
    }
}
