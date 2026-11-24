use serde_json::Value;

use super::{
    GuildAccess, LiveInfo, Member, MemberPage, Role, VoiceUser, bits_of, id_of, int_of, kind_name,
};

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
                Some(Role {
                    id: int_of(r.get("role_id"))?,
                    name: r
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    color: int_of(r.get("color"))
                        .and_then(|n| u32::try_from(n).ok())
                        .unwrap_or(0),
                    position: int_of(r.get("position")).unwrap_or(0),
                    hoist: int_of(r.get("hoist")).unwrap_or(0) != 0,
                    permissions: bits_of(r.get("permissions")),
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
        })
    }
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
        Some(Self {
            id: id_of(v.get("id"))?,
            username: s("username"),
            nickname: s("nickname"),
            identify_num: s("identify_num"),
            avatar: s("avatar"),
            online: v.get("online").and_then(Value::as_bool).unwrap_or(false),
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
        })
    }
}

impl MemberPage {
    #[allow(clippy::missing_errors_doc)]
    pub fn from_raw(data: &Value) -> Result<Self, String> {
        let Some(Value::Array(items)) = data.get("items") else {
            return Err(format!("成员列表格式异常：{}", kind_name(data)));
        };
        let meta = data.get("meta");
        let num = |v: Option<&Value>| int_of(v).and_then(|n| u64::try_from(n).ok()).unwrap_or(0);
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
        })
    }
}
