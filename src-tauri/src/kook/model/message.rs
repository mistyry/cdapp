use serde_json::Value;

use super::{Asset, ChannelUnread, History, MessageLocation, id_of, int_of, kind_name};

impl History {
    #[allow(clippy::missing_errors_doc)]
    pub fn from_raw(data: Value, page_size: usize) -> Result<Self, String> {
        let list = match data {
            Value::Null => {
                return Ok(Self {
                    items: Vec::new(),
                    end: true,
                });
            }
            Value::Array(a) => a,
            other => return Err(format!("历史消息格式异常：{}", kind_name(&other))),
        };
        let full = list.len() >= page_size;
        let mut items: Vec<Value> = list
            .into_iter()
            .filter(|m| id_of(m.get("rong_id")).is_some() || id_of(m.get("id")).is_some())
            .collect();
        items.sort_by_key(|m| int_of(m.get("create_at")).unwrap_or(0));
        Ok(Self { items, end: !full })
    }
}

impl Asset {
    #[allow(clippy::missing_errors_doc)]
    pub fn from_raw(data: &Value) -> Result<Self, String> {
        let url = data
            .get("url")
            .and_then(Value::as_str)
            .filter(|u| u.starts_with("https://"))
            .ok_or("上传结果缺少资源地址")?;
        Ok(Self::with_url(url.to_owned()))
    }
}

impl MessageLocation {
    #[allow(clippy::missing_errors_doc)]
    pub fn from_raw(data: &Value) -> Result<Self, String> {
        let id = id_of(data.get("id")).ok_or("消息查询结果缺少 ID")?;
        let channel_id = id_of(data.get("channel_id")).ok_or("消息查询结果缺少频道")?;
        Ok(Self {
            id,
            channel_id,
            create_at: int_of(data.get("create_at")).unwrap_or(0),
        })
    }
}

#[allow(clippy::missing_errors_doc)]
pub fn parse_unread(data: &Value) -> Result<Vec<ChannelUnread>, String> {
    let Value::Object(guilds) = data else {
        return Err(format!("未读响应格式异常：{}", kind_name(data)));
    };
    let mut out = Vec::new();
    for (key, g) in guilds {
        let guild_id = id_of(g.get("id")).unwrap_or_else(|| key.clone());
        let Some(Value::Object(chans)) = g.get("channels") else {
            continue;
        };
        for (ck, c) in chans {
            let channel_id = id_of(c.get("id")).unwrap_or_else(|| ck.clone());
            let unread = int_of(c.get("message_count")).unwrap_or(0) > 0;
            let mentions = int_of(c.get("mention_count"))
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0);
            if !unread && mentions == 0 {
                continue;
            }
            out.push(ChannelUnread {
                guild_id: guild_id.clone(),
                channel_id,
                unread: unread || mentions > 0,
                mentions,
                read_at: int_of(c.get("last_read_message_time")).unwrap_or(0),
            });
        }
    }
    Ok(out)
}
