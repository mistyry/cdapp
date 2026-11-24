use reqwest::Method;
use serde_json::{Value, json};

use super::super::model::{DmChat, DmPage, DmSent, History};
use super::{Api, HISTORY_PAGE, is_personal_emoji, nonce, reaction_settled};
use crate::error::{AppError, AppResult};

pub const DM_PAGE: usize = 50;
const DM_ALREADY_DELETED: i64 = 40001;

pub(super) fn dm_delete_result(body: &Value) -> AppResult<()> {
    let code = body.get("code").and_then(Value::as_i64).unwrap_or(400);
    if code == DM_ALREADY_DELETED {
        return Ok(());
    }
    let message = body
        .get("message")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
        .unwrap_or("请求被拒绝")
        .to_owned();
    Err(AppError::Api { code, message })
}

#[allow(clippy::missing_errors_doc)]
impl Api {
    pub async fn conversations(&self) -> AppResult<Value> {
        self.get("/api/v3/conversation/list-v2", &()).await
    }

    pub async fn dm_chats(&self, page: u32) -> AppResult<DmPage> {
        let (page, size) = (page.max(1).to_string(), DM_PAGE.to_string());
        let data = self
            .get(
                "/api/v3/user-chat/list",
                &[("page", page.as_str()), ("page_size", size.as_str())],
            )
            .await?;
        DmPage::from_raw(&data).map_err(AppError::Format)
    }

    pub async fn open_dm(&self, user_id: &str) -> AppResult<DmChat> {
        let data = self
            .post("/api/v3/user-chat/create", &json!({ "target_id": user_id }))
            .await?;
        DmChat::from_raw(&data).ok_or_else(|| AppError::Format("私信会话格式异常".into()))
    }

    pub async fn dm_messages(&self, chat_code: &str, before: Option<&str>) -> AppResult<History> {
        let size = HISTORY_PAGE.to_string();
        let mut query = vec![("chat_code", chat_code), ("page_size", size.as_str())];
        if let Some(id) = before.filter(|s| !s.is_empty()) {
            query.extend([("msg_id", id), ("flag", "before")]);
        }
        let data = self.get("/api/v3/direct-message/list", &query).await?;
        History::from_dm(&data, HISTORY_PAGE).map_err(AppError::Format)
    }

    pub async fn mark_dm_read(&self, chat_code: &str, msg_id: &str, time: i64) -> AppResult<()> {
        let body = json!([{
            "time": time, "msg_id": msg_id, "type": "message",
            "channel_or_code": chat_code, "clear_type": "user_chat",
        }]);
        self.post("/api/v3/message/batch-clear", &body)
            .await
            .map(drop)
    }

    pub async fn send_direct(
        &self,
        user_id: &str,
        kind: u8,
        content: &str,
        quote: Option<&str>,
    ) -> AppResult<DmSent> {
        let mut body =
            json!({ "type": kind, "target_id": user_id, "content": content, "nonce": nonce() });
        if let Some(q) = quote.filter(|q| !q.is_empty()) {
            body["quote"] = json!(q);
        }
        let data = self.post("/api/v3/direct-message/create", &body).await?;
        DmSent::from_raw(&data).map_err(AppError::Format)
    }

    pub async fn update_dm_message(&self, msg_id: &str, content: &str) -> AppResult<()> {
        self.post(
            "/api/v3/direct-message/update",
            &json!({ "msg_id": msg_id, "content": content }),
        )
        .await
        .map(drop)
    }

    pub async fn delete_dm_message(&self, msg_id: &str) -> AppResult<()> {
        let resp = self
            .request(
                Method::DELETE,
                &format!("/api/v2/user-chats/message/{msg_id}"),
            )
            .send()
            .await?;
        if resp.status() == reqwest::StatusCode::BAD_REQUEST {
            let body: Value = resp.json().await.unwrap_or(Value::Null);
            return dm_delete_result(&body);
        }
        Self::finish(resp).await.map(drop)
    }

    pub async fn dm_reaction(&self, msg_id: &str, emoji: &str, add: bool) -> AppResult<()> {
        if is_personal_emoji(emoji) {
            return self
                .reaction_v2("/api/v2/user-chats/reaction", msg_id, emoji, add)
                .await;
        }
        let path = if add {
            "/api/v3/direct-message/add-reaction"
        } else {
            "/api/v3/direct-message/delete-reaction"
        };
        match self
            .post(path, &json!({ "msg_id": msg_id, "emoji": emoji }))
            .await
        {
            Ok(_) => Ok(()),
            Err(e) if reaction_settled(add, &e) => Ok(()),
            Err(e) => Err(e),
        }
    }
}
