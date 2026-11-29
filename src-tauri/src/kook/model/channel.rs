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
        let category = int_of(v.get("is_category")).unwrap_or(0) != 0;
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
        let voice_quality = match v.get("voice_quality") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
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
            topic: v
                .get("topic")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            slow_mode: int_of(v.get("slow_mode"))
                .and_then(|n| u64::try_from(n).ok())
                .unwrap_or(0),
            slow_mode_reply: int_of(v.get("slow_mode_reply"))
                .and_then(|n| u64::try_from(n).ok())
                .unwrap_or(0),
            voice_quality,
            default_layout: int_of(v.get("default_layout")).unwrap_or(0),
            sort_order: int_of(v.get("sort_order")).unwrap_or(0),
            is_private: int_of(v.get("is_private")).unwrap_or(0) != 0,
            oopz_access: None,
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
    let mut top_level: i64 = 0;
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
        if let Some(o) = c.as_object_mut()
            && id_of(o.get("id")).is_some()
        {
            top_level += 1;
            o.insert("level".into(), Value::from(top_level));
        }
        out.push(c);
        let mut child_level: i64 = 0;
        for mut child in children {
            if let Some(o) = child.as_object_mut() {
                if id_of(o.get("id")).is_some() {
                    child_level += 1;
                    o.insert("level".into(), Value::from(child_level));
                }
                if let Some(p) = parent.as_ref() {
                    let missing = id_of(o.get("parent_id")).is_none();
                    if missing {
                        o.insert("parent_id".into(), p.clone());
                    }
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{flatten_view_channels, merge_channels};

    #[test]
    fn flatten_view_channels_normalizes_1_based_levels_preserving_tree_order() {
        let top = vec![
            json!({"id": "top-new", "type": 1, "parent_id": "", "level": 200}),
            json!({"id": "cat-1", "type": 0, "is_category": 1, "level": 10, "channels": [
                {"id": "sub-1", "type": 1, "parent_id": "cat-1", "level": 3},
                {"id": "sub-new", "type": 1, "parent_id": "", "level": 200},
                {"id": "sub-2", "type": 2, "parent_id": "cat-1", "level": 9},
            ]}),
            json!({"id": "cat-new", "type": 0, "is_category": 1, "level": 200, "channels": [
                {"id": "sub-3", "type": 4, "parent_id": "cat-new", "level": 200},
            ]}),
        ];
        let (list, skipped) = merge_channels([flatten_view_channels(&top)]);
        assert_eq!(skipped, 0);
        let summary: Vec<(&str, Option<&str>, i64)> = list
            .iter()
            .map(|c| (c.id.as_str(), c.parent_id.as_deref(), c.level))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("top-new", None, 1),
                ("cat-1", None, 2),
                ("sub-1", Some("cat-1"), 1),
                ("sub-new", Some("cat-1"), 2),
                ("sub-2", Some("cat-1"), 3),
                ("cat-new", None, 3),
                ("sub-3", Some("cat-new"), 1),
            ]
        );
    }
}
