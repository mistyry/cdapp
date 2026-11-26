use reqwest::Method;
use serde_json::{Value, json};

use super::super::emoji;
use super::super::model::{
    Channel, GuildAccess, MemberPage, Page, flatten_view_channels, id_str, merge_channels,
};
use super::Api;
use crate::error::{AppError, AppResult};

const MAX_CHANNEL_PAGES: u32 = 100;

fn merged(pages: impl IntoIterator<Item = Vec<Value>>) -> Vec<Channel> {
    let (list, skipped) = merge_channels(pages);
    if skipped > 0 {
        log::warn!("频道列表中 {skipped} 个条目缺少 ID，已跳过");
    }
    list
}

fn channels_of_view(view: &Value) -> Option<Vec<Channel>> {
    let top = view.get("channels")?.as_array().filter(|a| !a.is_empty())?;
    Some(merged([flatten_view_channels(top)]))
}

#[allow(clippy::missing_errors_doc)]
impl Api {
    pub async fn me(&self) -> AppResult<Value> {
        self.get("/api/v3/user/me", &()).await
    }

    pub async fn guilds(&self) -> AppResult<Value> {
        self.get(
            "/api/v3/guild/index",
            &[("guild_id", "none"), ("type", "-1")],
        )
        .await
    }

    pub async fn guild_folders(&self) -> AppResult<Value> {
        let v = self
            .get("/api/v3/guild/folders", &[("page_size", "1024")])
            .await?;
        Ok(v.get("items").cloned().unwrap_or(Value::Array(Vec::new())))
    }

    pub async fn sort_guilds(&self, folders: &[Value], guild_type: Option<u8>) -> AppResult<()> {
        let body = match guild_type {
            Some(kind) => json!({ "folders": folders, "type": kind }),
            None => json!({ "folders": folders }),
        };
        self.post("/api/v3/guild/sort", &body).await.map(drop)
    }

    pub async fn channels(&self, guild_id: &str) -> AppResult<Vec<Channel>> {
        let view = self.get("/api/v2/guild/view", &[("id", guild_id)]).await?;
        if let Some(list) = channels_of_view(&view) {
            return Ok(list);
        }
        self.channel_pages(guild_id).await
    }

    async fn channel_pages(&self, guild_id: &str) -> AppResult<Vec<Channel>> {
        let mut pages = Vec::new();
        let mut page = 1u32;
        loop {
            let n = page.to_string();
            let data = self
                .get(
                    "/api/v3/channel/list",
                    &[("guild_id", guild_id), ("page", &n), ("page_size", "50")],
                )
                .await?;
            let p = Page::from_raw(data).map_err(AppError::Format)?;
            let empty = p.items.is_empty();
            pages.push(p.items);
            if empty || page >= p.page_total.min(MAX_CHANNEL_PAGES) {
                if p.page_total > MAX_CHANNEL_PAGES {
                    log::warn!("频道列表超过 {MAX_CHANNEL_PAGES} 页，已截断");
                }
                break;
            }
            page += 1;
        }
        Ok(merged(pages))
    }

    pub async fn channel_guild(&self, channel_id: &str) -> AppResult<String> {
        let v = self
            .get("/api/v3/channel/view", &[("target_id", channel_id)])
            .await?;
        id_str(v.get("guild_id"))
            .filter(|g| !g.is_empty())
            .ok_or_else(|| AppError::Format("频道详情缺少服务器 ID".into()))
    }

    pub async fn guild_access(&self, guild_id: &str) -> AppResult<GuildAccess> {
        let data = self.get("/api/v2/guild/view", &[("id", guild_id)]).await?;
        GuildAccess::from_raw(&data).map_err(AppError::Format)
    }

    pub async fn emojis(&self) -> AppResult<emoji::EmojiSet> {
        let (g, p, j) = tokio::join!(
            self.get("/api/v3/vip-expression/get-all-emojis", &()),
            self.get("/api/v3/user-emoji/all", &()),
            self.get("/api/v3/vip-expression/join-list", &())
        );
        let guilds = emoji::parse_guilds(&g?).map_err(AppError::Format)?;
        let personal = match p.map(|v| emoji::parse_personal(&v)) {
            Ok(Ok(list)) => Some(list),
            Ok(Err(e)) => {
                log::warn!("个人表情格式异常：{e}");
                None
            }
            Err(AppError::Unauthorized(m)) => return Err(AppError::Unauthorized(m)),
            Err(e) => {
                log::warn!("个人表情读取失败：{e}");
                None
            }
        };
        let joined = match j.map(|v| emoji::parse_joined(&v)) {
            Ok(Ok(list)) => Some(list),
            Ok(Err(e)) => {
                log::warn!("已添加表情组格式异常：{e}");
                None
            }
            Err(AppError::Unauthorized(m)) => return Err(AppError::Unauthorized(m)),
            Err(e) => {
                log::warn!("已添加表情组读取失败：{e}");
                None
            }
        };
        Ok(emoji::EmojiSet {
            guilds,
            joined,
            personal_failed: personal.is_none(),
            personal: personal.unwrap_or_default(),
        })
    }

    pub async fn members(
        &self,
        guild_id: &str,
        channel_id: Option<&str>,
        page: u32,
    ) -> AppResult<MemberPage> {
        let n = page.max(1).to_string();
        let mut q = vec![("guild_id", guild_id), ("page", &n), ("page_size", "50")];
        if let Some(c) = channel_id {
            q.push(("channel_id", c));
        }
        let data = self.get("/api/v3/guild/user-list", &q).await?;
        MemberPage::from_raw(&data).map_err(AppError::Format)
    }

    pub async fn subscribe_members(
        &self,
        channel_id: &str,
        start: i64,
        end: i64,
        session: &str,
    ) -> AppResult<Value> {
        Self::send(
            self.request(Method::POST, "/api/v3/guild/users-v4-subscribe")
                .header("x-client-sessionid", session)
                .json(&json!({
                    "channel_id": channel_id,
                    "listen_start": start,
                    "listen_end": end,
                })),
        )
        .await
    }

    pub async fn activate_guild(&self, guild_id: &str, session_id: &str) -> AppResult<Value> {
        self.get_with_session(
            "/api/v2/guild/view",
            &[("id", guild_id), ("active_id", guild_id)],
            session_id,
        )
        .await
    }

    pub async fn guild_mute(
        &self,
        guild_id: &str,
        user_id: &str,
        kind: u8,
        on: bool,
    ) -> AppResult<()> {
        let body = json!({ "type": kind, "guild_id": guild_id, "user_id": user_id });
        if on {
            self.post("/api/v2/guild-mutes", &body).await.map(drop)
        } else {
            self.delete_json("/api/v2/guild-mutes", &body)
                .await
                .map(drop)
        }
    }

    pub async fn guild_mutes(&self, guild_id: &str) -> AppResult<(Vec<String>, Vec<String>)> {
        let v = self
            .get(&format!("/api/v2/guild-mutes/{guild_id}"), &())
            .await?;
        let ids = |k: &str| -> Vec<String> {
            v.get(k)
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| match x {
                            Value::String(s) if !s.is_empty() => Some(s.clone()),
                            Value::Number(n) => Some(n.to_string()),
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        Ok((ids("1"), ids("2")))
    }

    pub async fn voice_kick(&self, channel_id: &str, user_id: &str) -> AppResult<()> {
        self.post(
            "/api/v3/channel/kickout",
            &json!({ "channel_id": channel_id, "user_id": user_id }),
        )
        .await
        .map(drop)
    }

    pub async fn voice_move(&self, channel_id: &str, user_id: &str) -> AppResult<()> {
        self.post(
            "/api/v3/channel/move-user",
            &json!({ "target_id": channel_id, "user_ids": [user_id] }),
        )
        .await
        .map(drop)
    }

    pub async fn guild_kick(&self, guild_id: &str, user_id: &str) -> AppResult<()> {
        self.post(
            "/api/v3/guild/kickout",
            &json!({ "guild_id": guild_id, "target_id": user_id }),
        )
        .await
        .map(drop)
    }

    pub async fn guild_ban(&self, guild_id: &str, user_id: &str) -> AppResult<()> {
        self.post(
            "/api/v3/blacklist/create",
            &json!({ "guild_id": guild_id, "target_id": user_id, "remark": "", "del_msg_days": 0 }),
        )
        .await
        .map(drop)
    }
}
