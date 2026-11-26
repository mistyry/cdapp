use reqwest::Method;
use serde_json::{Value, json};

use super::super::cache::CachedSticker;
use super::{OopzApi, now_micros_str, value_string};
use crate::error::AppResult;

impl OopzApi {
    pub(crate) async fn messages_before(
        &self,
        area_id: &str,
        channel_id: &str,
        size: u32,
        before_msg_id: Option<&str>,
    ) -> AppResult<Value> {
        let query = {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            ser.append_pair("area", area_id)
                .append_pair("channel", channel_id)
                .append_pair("size", &size.to_string());
            if let Some(id) = before_msg_id.filter(|s| !s.is_empty()) {
                ser.append_pair("messageId", id);
            }
            ser.finish()
        };
        let target = format!("/im/session/v2/messageBefore?{query}");
        self.send_json(Method::GET, &target, None).await
    }

    pub(crate) async fn message_details(
        &self,
        is_dm: bool,
        items: &[(&str, &str)],
    ) -> AppResult<Value> {
        if items.is_empty() {
            return Ok(json!({ "images": [], "videos": [] }));
        }
        let path = if is_dm {
            "/im/session/v1/imMessageDetails"
        } else {
            "/im/session/v1/gimMessageDetails"
        };
        let payload: Vec<Value> = items
            .iter()
            .map(|(id, kind)| json!({ "messageId": id, "type": kind }))
            .collect();
        let body = serde_json::to_string(&payload)?;
        self.send_json(Method::POST, path, Some(&body)).await
    }

    pub(crate) async fn official_stickers(&self) -> AppResult<Value> {
        self.send_json(Method::GET, "/uni/officialSticker/v2/list", None)
            .await
    }

    pub(crate) async fn message_reactions(
        &self,
        is_dm: bool,
        msg_ids: &[&str],
    ) -> AppResult<Value> {
        if msg_ids.is_empty() {
            return Ok(Value::Array(Vec::new()));
        }
        let path = if is_dm {
            "/im/session/v1/imReactions"
        } else {
            "/im/session/v1/gimReactions"
        };
        let payload: Vec<Value> = msg_ids
            .iter()
            .map(|id| json!({ "messageId": id }))
            .collect();
        let body = serde_json::to_string(&payload)?;
        self.send_json(Method::POST, path, Some(&body)).await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn send_gim_message(
        &self,
        area_id: &str,
        channel_id: &str,
        is_voice: bool,
        content: &str,
        reference_msg_id: Option<&str>,
        attachments: &[Value],
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("a", area_id)
            .append_pair("c", channel_id)
            .finish();
        let ts = now_micros_str();
        let mut msg = serde_json::Map::new();
        msg.insert("area".into(), Value::String(area_id.to_owned()));
        msg.insert("channel".into(), Value::String(channel_id.to_owned()));
        msg.insert("target".into(), Value::String(String::new()));
        msg.insert("clientMessageId".into(), Value::String(ts.clone()));
        msg.insert("timestamp".into(), Value::String(ts));
        msg.insert("isMentionAll".into(), Value::Bool(false));
        msg.insert("mentionList".into(), Value::Array(Vec::new()));
        msg.insert("styleTags".into(), Value::Array(Vec::new()));
        msg.insert(
            "referenceMessageId".into(),
            reference_msg_id
                .filter(|s| !s.is_empty())
                .map_or(Value::Null, |s| Value::String(s.to_owned())),
        );
        msg.insert("animated".into(), Value::Bool(false));
        msg.insert("displayName".into(), Value::String(String::new()));
        msg.insert("duration".into(), json!(0));
        msg.insert("content".into(), Value::String(content.to_owned()));
        msg.insert("attachments".into(), Value::Array(attachments.to_vec()));
        if is_voice {
            msg.insert("channelType".into(), Value::String("VOICE".into()));
        }
        let body = serde_json::to_string(&json!({ "message": Value::Object(msg) }))?;
        let target = format!("/im/session/v2/sendGimMessage?{query}");
        self.send_json(Method::POST, &target, Some(&body)).await
    }

    pub(crate) async fn edit_gim_message(
        &self,
        area_id: &str,
        channel_id: &str,
        msg_id: &str,
        raw_ts: &str,
        text: &str,
        is_voice: bool,
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("a", area_id)
            .append_pair("c", channel_id)
            .finish();
        let body = build_edit_payload(area_id, channel_id, "", msg_id, raw_ts, text, is_voice)?;
        let target = format!("/im/session/v1/editGimMessage?{query}");
        self.send_json(Method::POST, &target, Some(&body)).await
    }

    pub(crate) async fn recall_gim(
        &self,
        area_id: &str,
        channel_id: &str,
        msg_id: &str,
        raw_ts: &str,
        is_voice: bool,
    ) -> AppResult<Value> {
        let query = {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            if is_voice {
                ser.append_pair("channelType", "VOICE");
            }
            ser.append_pair("area", area_id)
                .append_pair("channel", channel_id)
                .append_pair("messageId", msg_id)
                .append_pair("timestamp", raw_ts)
                .append_pair("target", "")
                .finish()
        };
        let mut payload = serde_json::Map::new();
        if is_voice {
            payload.insert("channelType".into(), Value::String("VOICE".into()));
        }
        payload.insert("area".into(), Value::String(area_id.to_owned()));
        payload.insert("channel".into(), Value::String(channel_id.to_owned()));
        payload.insert("target".into(), Value::String(String::new()));
        payload.insert("messageId".into(), Value::String(msg_id.to_owned()));
        payload.insert("timestamp".into(), Value::String(raw_ts.to_owned()));
        let body = serde_json::to_string(&Value::Object(payload))?;
        let target = format!("/im/session/v1/recallGim?{query}");
        self.send_json(Method::POST, &target, Some(&body)).await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn gim_reaction(
        &self,
        area_id: &str,
        channel_id: &str,
        msg_id: &str,
        emoji: &str,
        anchor: &str,
        add: bool,
        is_voice: bool,
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("a", area_id)
            .append_pair("c", channel_id)
            .finish();
        let mut payload = serde_json::Map::new();
        if is_voice {
            payload.insert("channelType".into(), Value::String("VOICE".into()));
        }
        payload.insert("messageId".into(), Value::String(msg_id.to_owned()));
        payload.insert("emoji".into(), Value::String(emoji.to_owned()));
        payload.insert(
            "type".into(),
            Value::String(if add { "REPLY" } else { "WITHDRAWN" }.into()),
        );
        payload.insert("channel".into(), Value::String(channel_id.to_owned()));
        payload.insert("area".into(), Value::String(area_id.to_owned()));
        payload.insert("target".into(), Value::String(String::new()));
        payload.insert("anchor".into(), Value::String(anchor.to_owned()));
        let body = serde_json::to_string(&Value::Object(payload))?;
        let target = format!("/im/session/v1/gimReaction?{query}");
        self.send_json(Method::POST, &target, Some(&body)).await
    }

    pub(crate) async fn save_read_status(
        &self,
        area_id: &str,
        channel_id: &str,
        person_uid: &str,
        msg_id: &str,
    ) -> AppResult<Value> {
        let body = serde_json::to_string(&json!({
            "area": area_id,
            "status": [{
                "person": person_uid,
                "channel": channel_id,
                "messageId": msg_id
            }]
        }))?;
        self.send_json(Method::POST, "/im/session/v1/saveReadStatus", Some(&body))
            .await
    }
}

pub(super) fn build_edit_payload(
    area_id: &str,
    channel_id: &str,
    target_uid: &str,
    msg_id: &str,
    raw_ts: &str,
    text: &str,
    is_voice: bool,
) -> AppResult<String> {
    let mut map = serde_json::Map::new();
    map.insert("area".into(), Value::String(area_id.to_owned()));
    map.insert("channel".into(), Value::String(channel_id.to_owned()));
    map.insert("target".into(), Value::String(target_uid.to_owned()));
    map.insert("messageId".into(), Value::String(msg_id.to_owned()));
    map.insert("clientMessageId".into(), Value::String(now_micros_str()));
    map.insert("timestamp".into(), Value::String(raw_ts.to_owned()));
    map.insert("isMentionAll".into(), Value::Bool(false));
    map.insert("mentionList".into(), Value::Array(Vec::new()));
    map.insert("styleTags".into(), Value::Array(Vec::new()));
    map.insert("referenceMessageId".into(), Value::Null);
    map.insert("animated".into(), Value::Bool(false));
    map.insert("displayName".into(), Value::String(String::new()));
    map.insert("duration".into(), json!(0));
    map.insert("text".into(), Value::String(text.to_owned()));
    map.insert("attachments".into(), Value::Array(Vec::new()));
    map.insert("changeAttachments".into(), Value::Array(Vec::new()));
    if is_voice {
        map.insert("channelType".into(), Value::String("VOICE".into()));
    }
    Ok(serde_json::to_string(&Value::Object(map))?)
}

#[must_use]
pub(crate) fn parse_official_stickers(data: &Value) -> Vec<CachedSticker> {
    let mut out = Vec::new();
    let Some(packs) = data.get("list").and_then(Value::as_array) else {
        return out;
    };
    for pack in packs {
        let Some(stickers) = pack.get("sticker").and_then(Value::as_array) else {
            continue;
        };
        for item in stickers {
            let id = value_string(item.get("id"));
            let source_url = value_string(item.get("sourceUrl"));
            let preview_url = value_string(item.get("previewUrl"));
            let url = if source_url.starts_with("https://") {
                source_url
            } else if preview_url.starts_with("https://") {
                preview_url
            } else {
                continue;
            };
            if id.is_empty() {
                continue;
            }
            let name = value_string(item.get("name"));
            let width = item
                .get("width")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0);
            let height = item
                .get("height")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0);
            out.push(CachedSticker {
                id,
                name,
                url,
                width,
                height,
            });
        }
    }
    out
}
