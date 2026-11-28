use serde_json::Value;

use super::{DmChat, DmPage, DmSent, DmUser, History, id_of, int_of, is_mobile_os, kind_name};

impl DmChat {
    #[must_use]
    pub fn from_raw(v: &Value) -> Option<Self> {
        let code = v
            .get("code")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())?;
        let t = v.get("target_info")?;
        let s = |o: &Value, k: &str| {
            o.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let flag = |k: &str| match t.get(k) {
            Some(Value::Bool(b)) => *b,
            other => int_of(other).unwrap_or(0) != 0,
        };
        let online = flag("online");
        let mobile_online = online && is_mobile_os(&s(t, "os"));
        Some(Self {
            code: code.to_owned(),
            target: DmUser {
                id: id_of(t.get("id"))?,
                username: s(t, "username"),
                nickname: s(t, "nickname"),
                identify_num: s(t, "identify_num"),
                avatar: s(t, "avatar"),
                online,
                mobile_online,
                bot: flag("bot"),
                system: flag("is_sys"),
            },
            preview: s(v, "last_msg_content"),
            latest_at: int_of(v.get("latest_msg_time")).unwrap_or(0),
            read_at: int_of(v.get("last_read_time")).unwrap_or(0),
            unread: int_of(v.get("unread_count"))
                .and_then(|n| u64::try_from(n).ok())
                .unwrap_or(0),
        })
    }
}

impl DmPage {
    #[allow(clippy::missing_errors_doc)]
    pub fn from_raw(data: &Value) -> Result<Self, String> {
        let Some(Value::Array(items)) = data.get("items") else {
            return Err(format!("私信列表格式异常：{}", kind_name(data)));
        };
        let meta = data.get("meta");
        let num = |k: &str| int_of(meta.and_then(|m| m.get(k))).unwrap_or(0);
        let mut items: Vec<DmChat> = items.iter().filter_map(DmChat::from_raw).collect();
        items.sort_by_key(|c| std::cmp::Reverse(c.latest_at));
        Ok(Self {
            page: u32::try_from(num("page")).unwrap_or(1).max(1),
            page_total: u32::try_from(num("page_total")).unwrap_or(1),
            total: u64::try_from(num("total")).unwrap_or(0),
            items,
        })
    }
}

impl History {
    #[allow(clippy::missing_errors_doc)]
    pub fn from_dm(data: &Value, page_size: usize) -> Result<Self, String> {
        let Some(Value::Array(list)) = data.get("items") else {
            return Err(format!("私信历史格式异常：{}", kind_name(data)));
        };
        let full = list.len() >= page_size;
        let mut items: Vec<Value> = list
            .iter()
            .filter(|m| id_of(m.get("id")).is_some())
            .cloned()
            .collect();
        items.sort_by_key(|m| int_of(m.get("create_at")).unwrap_or(0));
        Ok(Self { items, end: !full })
    }
}

impl DmSent {
    #[allow(clippy::missing_errors_doc)]
    pub fn from_raw(data: &Value) -> Result<Self, String> {
        let id = id_of(data.get("msg_id")).ok_or("私信发送结果缺少消息 ID")?;
        Ok(Self {
            id,
            code: id_of(data.get("code")).unwrap_or_default(),
            create_at: int_of(data.get("msg_timestamp")).unwrap_or(0),
            raw_timestamp: String::new(),
        })
    }
}
