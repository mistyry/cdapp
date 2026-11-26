use serde_json::Value;

use super::{
    Channel, ChannelKind, Overwrite, Page, UserOverwrite, VoiceUser, bits_of, id_of, int_of,
};

fn overwrites_of(v: &Value) -> (Vec<Overwrite>, Vec<UserOverwrite>) {
    let list = |k: &str| {
        v.get(k)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let roles = list("permission_overwrites")
        .iter()
        .filter_map(|o| {
            Some(Overwrite {
                role_id: int_of(o.get("role_id"))?,
                allow: bits_of(o.get("allow")),
                deny: bits_of(o.get("deny")),
            })
        })
        .collect();
    let users = list("permission_users")
        .iter()
        .filter_map(|o| {
            Some(UserOverwrite {
                user_id: id_of(o.get("user_id")).or_else(|| id_of(o.get("user")?.get("id")))?,
                allow: bits_of(o.get("allow")),
                deny: bits_of(o.get("deny")),
            })
        })
        .collect();
    (roles, users)
}

impl Channel {
    #[must_use]
    pub fn from_raw(v: &Value) -> Option<Self> {
        let id = id_of(v.get("id"))?;
        let raw_type = int_of(v.get("type")).unwrap_or(-1);
        let category = v.get("is_category").and_then(Value::as_bool) == Some(true);
        let kind = match raw_type {
            0 => ChannelKind::Category,
            _ if category => ChannelKind::Category,
            1 => ChannelKind::Text,
            2 => ChannelKind::Voice,
            4 => ChannelKind::Article,
            5 => ChannelKind::Radio,
            _ => ChannelKind::Unknown,
        };
        let (overwrites, user_overwrites) = overwrites_of(v);
        Some(Self {
            overwrites,
            user_overwrites,
            has_password: int_of(v.get("has_password")).unwrap_or(0) != 0,
            permission_sync: int_of(v.get("permission_sync")).unwrap_or(0) != 0,
            name: v
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            kind,
            raw_type,
            parent_id: id_of(v.get("parent_id")).filter(|p| *p != id),
            level: int_of(v.get("level")).unwrap_or(0),
            limit: int_of(v.get("limit_amount"))
                .and_then(|n| u64::try_from(n).ok())
                .unwrap_or(0),
            preview: v
                .get("last_msg_content")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            users: v
                .get("users")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(VoiceUser::from_raw).collect())
                .unwrap_or_default(),
            secret: false,
            home: false,
            temp: false,
            raw_kind: String::new(),
            id,
        })
    }
}

impl Page {
    #[allow(clippy::missing_errors_doc)]
    pub fn from_raw(data: Value) -> Result<Self, String> {
        let Value::Object(mut map) = data else {
            return Err("频道列表响应不是对象".into());
        };
        let Some(Value::Array(items)) = map.remove("items") else {
            return Err("频道列表响应缺少 items".into());
        };
        let page_total = map
            .get("meta")
            .and_then(|m| int_of(m.get("page_total")))
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(1);
        Ok(Self { items, page_total })
    }
}

#[must_use]
pub fn flatten_view_channels(top: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    for c in top {
        let mut c = c.clone();
        let children = c
            .as_object_mut()
            .and_then(|o| o.remove("channels"))
            .and_then(|v| match v {
                Value::Array(a) => Some(a),
                _ => None,
            })
            .unwrap_or_default();
        let parent = c.get("id").cloned();
        out.push(c);
        for mut child in children {
            if let (Some(o), Some(p)) = (child.as_object_mut(), parent.as_ref()) {
                let missing = o.get("parent_id").is_none_or(|v| v.as_str() == Some(""));
                if missing {
                    o.insert("parent_id".into(), p.clone());
                }
            }
            out.push(child);
        }
    }
    out
}

#[must_use]
pub fn merge_channels(pages: impl IntoIterator<Item = Vec<Value>>) -> (Vec<Channel>, usize) {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut skipped = 0;
    for v in pages.into_iter().flatten() {
        match Channel::from_raw(&v) {
            Some(c) if seen.insert(c.id.clone()) => out.push(c),
            Some(_) => {}
            None => skipped += 1,
        }
    }
    (out, skipped)
}
