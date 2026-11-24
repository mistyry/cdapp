use reqwest::Method;
use serde_json::{Value, json};

use super::super::model::{Asset, ChannelUnread, History, MessageLocation, parse_unread};
use super::{Api, is_personal_emoji, nonce, reaction_settled};
use crate::error::{AppError, AppResult};

pub const HISTORY_PAGE: usize = 50;
const MESSAGE_GONE: i64 = 40012;

pub mod msg_type {
    pub const TEXT: u8 = 1;
    pub const IMAGE: u8 = 2;
    pub const FILE: u8 = 4;
    pub const KMARKDOWN: u8 = 9;
}

pub const UPLOAD_LIMIT: u64 = 5 * 1024 * 1024;
const UPLOAD_CHUNK: usize = 64 * 1024;

#[allow(clippy::missing_errors_doc)]
pub fn check_upload(size: u64) -> AppResult<()> {
    if size == 0 {
        return Err(AppError::Other("不能上传空文件".into()));
    }
    if size > UPLOAD_LIMIT {
        return Err(AppError::Other("文件超过 5 MB 上限".into()));
    }
    Ok(())
}

#[allow(clippy::missing_errors_doc)]
impl Api {
    pub async fn messages(&self, channel_id: &str, before: Option<&str>) -> AppResult<History> {
        self.history_page(channel_id, "before", before.unwrap_or(""))
            .await
    }

    pub async fn messages_after(&self, channel_id: &str, after: &str) -> AppResult<History> {
        self.history_page(channel_id, "after", after).await
    }

    async fn history_page(&self, channel_id: &str, flag: &str, msgid: &str) -> AppResult<History> {
        let size = HISTORY_PAGE.to_string();
        let data = self
            .get(
                &format!("/api/v2/messages/{channel_id}"),
                &[
                    ("flag", flag),
                    ("page_size", size.as_str()),
                    ("msgid", msgid),
                ],
            )
            .await?;
        History::from_raw(data, HISTORY_PAGE).map_err(AppError::Format)
    }

    pub async fn locate_message(&self, msg_id: &str) -> AppResult<Option<MessageLocation>> {
        match self
            .get("/api/v3/message/view", &[("msg_id", msg_id)])
            .await
        {
            Ok(data) => MessageLocation::from_raw(&data)
                .map(Some)
                .map_err(AppError::Format),
            Err(AppError::Api {
                code: MESSAGE_GONE, ..
            }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn send_message(
        &self,
        channel_id: &str,
        kind: u8,
        content: &str,
        quote: Option<&str>,
    ) -> AppResult<Value> {
        let mut body =
            json!({ "type": kind, "target_id": channel_id, "content": content, "nonce": nonce() });
        if let Some(q) = quote {
            body["quote"] = json!(q);
        }
        self.post("/api/v3/message/create", &body).await
    }

    pub async fn update_message(&self, msg_id: &str, content: &str) -> AppResult<()> {
        self.post(
            "/api/v3/message/update",
            &json!({ "msg_id": msg_id, "content": content }),
        )
        .await
        .map(drop)
    }

    pub async fn delete_message(&self, msg_id: &str) -> AppResult<()> {
        self.delete(&format!("/api/v2/messages/0/{msg_id}"))
            .await
            .map(drop)
    }

    pub async fn reaction(&self, msg_id: &str, emoji: &str, add: bool) -> AppResult<()> {
        if is_personal_emoji(emoji) {
            return self
                .reaction_v2("/api/v2/messages/reaction", msg_id, emoji, add)
                .await;
        }
        let path = if add {
            "/api/v3/message/add-reaction"
        } else {
            "/api/v3/message/delete-reaction"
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

    pub async fn mark_read(&self, channel_id: &str, msg_id: &str, time: i64) -> AppResult<Value> {
        let body = json!([{
            "time": time, "msg_id": msg_id, "type": "message",
            "channel_or_code": channel_id, "clear_type": "channel",
        }]);
        self.post("/api/v3/message/batch-clear", &body).await
    }

    pub async fn unread(&self) -> AppResult<Vec<ChannelUnread>> {
        let data = self.get("/api/v2/messages/unread", &()).await?;
        parse_unread(&data).map_err(AppError::Format)
    }

    pub async fn upload(
        &self,
        file_name: String,
        bytes: Vec<u8>,
        progress: impl Fn(u64, u64) + Send + Sync + 'static,
    ) -> AppResult<Asset> {
        check_upload(bytes.len() as u64)?;
        let total = bytes.len() as u64;
        let chunks: Vec<Vec<u8>> = bytes.chunks(UPLOAD_CHUNK).map(<[u8]>::to_vec).collect();
        let mut sent = 0u64;
        let stream = futures_util::stream::iter(chunks.into_iter().map(move |c| {
            sent += c.len() as u64;
            progress(sent, total);
            Ok::<_, std::io::Error>(c)
        }));
        let part =
            reqwest::multipart::Part::stream_with_length(reqwest::Body::wrap_stream(stream), total)
                .file_name(file_name);
        let form = reqwest::multipart::Form::new().part("file", part);
        let data = Self::send(
            self.request(Method::POST, "/api/v3/asset/create")
                .multipart(form),
        )
        .await?;
        Asset::from_raw(&data).map_err(AppError::Format)
    }
}
