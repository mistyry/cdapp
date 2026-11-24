use reqwest::Method;
use serde_json::{Value, json};

use super::message::build_edit_payload;
use super::{OopzApi, now_micros_str};
use crate::error::AppResult;

impl OopzApi {
    pub(crate) async fn dm_sessions(&self) -> AppResult<Value> {
        self.send_json(Method::POST, "/im/session/v1/sessions", Some("{}"))
            .await
    }

    pub(crate) async fn open_dm(&self, target_uid: &str) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("target", target_uid)
            .finish();
        let target = format!("/client/v1/chat/v1/to?{query}");
        let body = serde_json::to_string(&json!({ "target": target_uid }))?;
        self.send_json(Method::PATCH, &target, Some(&body)).await
    }

    pub(crate) async fn send_im_message(
        &self,
        session_id: &str,
        target_uid: &str,
        content: &str,
        reference_msg_id: Option<&str>,
        attachments: &[Value],
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("c", session_id)
            .finish();
        let ts = now_micros_str();
        let body = serde_json::to_string(&json!({
            "message": {
                "area": "",
                "channel": session_id,
                "target": target_uid,
                "clientMessageId": ts,
                "timestamp": ts,
                "isMentionAll": false,
                "mentionList": [],
                "styleTags": [],
                "referenceMessageId": reference_msg_id.filter(|s| !s.is_empty()),
                "animated": false,
                "displayName": "",
                "duration": 0,
                "content": content,
                "attachments": attachments
            }
        }))?;
        let target = format!("/im/session/v2/sendImMessage?{query}");
        self.send_json(Method::POST, &target, Some(&body)).await
    }

    pub(crate) async fn edit_im_message(
        &self,
        session_id: &str,
        target_uid: &str,
        msg_id: &str,
        raw_ts: &str,
        text: &str,
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("c", session_id)
            .finish();
        let body = build_edit_payload("", session_id, target_uid, msg_id, raw_ts, text, false)?;
        let target = format!("/im/session/v1/editImMessage?{query}");
        self.send_json(Method::POST, &target, Some(&body)).await
    }

    pub(crate) async fn recall_im(
        &self,
        session_id: &str,
        target_uid: &str,
        msg_id: &str,
        raw_ts: &str,
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("area", "")
            .append_pair("channel", session_id)
            .append_pair("messageId", msg_id)
            .append_pair("timestamp", raw_ts)
            .append_pair("target", target_uid)
            .finish();
        let body = serde_json::to_string(&json!({
            "area": "",
            "channel": session_id,
            "messageId": msg_id,
            "timestamp": raw_ts,
            "target": target_uid
        }))?;
        let target = format!("/im/session/v1/recallIm?{query}");
        self.send_json(Method::POST, &target, Some(&body)).await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn im_reaction(
        &self,
        session_id: &str,
        target_uid: &str,
        anchor_uid: &str,
        msg_id: &str,
        emoji: &str,
        add: bool,
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("c", session_id)
            .finish();
        let body = serde_json::to_string(&json!({
            "messageId": msg_id,
            "emoji": emoji,
            "type": if add { "REPLY" } else { "WITHDRAWN" },
            "channel": session_id,
            "area": "",
            "target": target_uid,
            "anchor": anchor_uid
        }))?;
        let target = format!("/im/session/v1/imReaction?{query}");
        self.send_json(Method::POST, &target, Some(&body)).await
    }
}
