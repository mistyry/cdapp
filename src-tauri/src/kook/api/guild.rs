use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use reqwest::Method;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::watch;

use super::super::emoji;
use super::super::model::{
    Channel, GuildAccess, MemberPage, Page, flatten_view_channels, id_str, merge_channels,
};
use super::Api;
use crate::error::{AppError, AppResult};

const MAX_CHANNEL_PAGES: u32 = 100;
const VIEW_CHANNELS: u8 = 1;
const VIEW_ACCESS: u8 = 2;

type GuildViewKey = (String, Option<[u8; 32]>, String);
type GuildViewOutcome = Option<Option<Arc<Value>>>;

struct InflightSlot {
    seq: u64,
    mask: u8,
    tx: watch::Sender<GuildViewOutcome>,
}

#[derive(Default)]
struct GuildViewPool {
    next_seq: u64,
    inflight: HashMap<GuildViewKey, InflightSlot>,
}

static GUILD_VIEWS: OnceLock<Mutex<GuildViewPool>> = OnceLock::new();

fn guild_view_pool() -> &'static Mutex<GuildViewPool> {
    GUILD_VIEWS.get_or_init(|| Mutex::new(GuildViewPool::default()))
}

fn token_digest(token: Option<&str>) -> Option<[u8; 32]> {
    token.map(|t| Sha256::digest(t.as_bytes()).into())
}

pub(crate) fn clear_guild_view_pool() {
    if let Ok(mut pool) = guild_view_pool().lock() {
        pool.inflight.clear();
    }
}

pub(crate) fn invalidate_guild_view(guild_id: &str) {
    let guild_id = guild_id.trim();
    if guild_id.is_empty() {
        return;
    }
    if let Ok(mut pool) = guild_view_pool().lock() {
        pool.inflight.retain(|(_, _, gid), _| gid != guild_id);
    }
}

#[cfg(test)]
pub(super) fn guild_view_inflight_count() -> usize {
    guild_view_pool()
        .lock()
        .map_or(0, |pool| pool.inflight.len())
}

#[cfg(test)]
pub(super) fn guild_view_inflight_mask(base: &str, token: Option<&str>, guild_id: &str) -> u8 {
    let key = (base.to_owned(), token_digest(token), guild_id.to_owned());
    guild_view_pool()
        .lock()
        .ok()
        .and_then(|pool| pool.inflight.get(&key).map(|slot| slot.mask))
        .unwrap_or(0)
}

#[cfg(test)]
pub(super) fn guild_view_inflight_receivers(
    base: &str,
    token: Option<&str>,
    guild_id: &str,
) -> usize {
    let key = (base.to_owned(), token_digest(token), guild_id.to_owned());
    guild_view_pool()
        .lock()
        .ok()
        .and_then(|pool| pool.inflight.get(&key).map(|slot| slot.tx.receiver_count()))
        .unwrap_or(0)
}

struct InflightGuard {
    key: GuildViewKey,
    seq: u64,
    tx: Option<watch::Sender<GuildViewOutcome>>,
}

impl InflightGuard {
    fn finish(mut self, value: Arc<Value>) {
        if let Ok(mut pool) = guild_view_pool().lock()
            && pool
                .inflight
                .get(&self.key)
                .is_some_and(|e| e.seq == self.seq)
        {
            pool.inflight.remove(&self.key);
        }
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Some(Some(value)));
        }
    }
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            if let Ok(mut pool) = guild_view_pool().lock()
                && pool
                    .inflight
                    .get(&self.key)
                    .is_some_and(|e| e.seq == self.seq)
            {
                pool.inflight.remove(&self.key);
            }
            let _ = tx.send(Some(None));
        }
    }
}

enum ViewLookup {
    Wait(watch::Receiver<GuildViewOutcome>),
    Lead(InflightGuard),
}

fn lookup_guild_view(key: GuildViewKey, caller_bit: u8) -> Option<ViewLookup> {
    let mut pool = guild_view_pool().lock().ok()?;
    if let Some(slot) = pool.inflight.get_mut(&key) {
        slot.mask |= caller_bit;
        return Some(ViewLookup::Wait(slot.tx.subscribe()));
    }
    pool.next_seq = pool.next_seq.wrapping_add(1);
    let seq = pool.next_seq;
    let (tx, _rx) = watch::channel(None);
    pool.inflight.insert(
        key.clone(),
        InflightSlot {
            seq,
            mask: caller_bit,
            tx: tx.clone(),
        },
    );
    Some(ViewLookup::Lead(InflightGuard {
        key,
        seq,
        tx: Some(tx),
    }))
}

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

    async fn guild_view(&self, guild_id: &str, caller_bit: u8) -> AppResult<Arc<Value>> {
        let key = (
            self.base.clone(),
            token_digest(self.token.as_deref()),
            guild_id.to_owned(),
        );
        match lookup_guild_view(key, caller_bit) {
            Some(ViewLookup::Wait(mut rx)) => {
                loop {
                    if let Some(outcome) = rx.borrow_and_update().clone() {
                        if let Some(val) = outcome {
                            return Ok(val);
                        }
                        break;
                    }
                    if rx.changed().await.is_err() {
                        break;
                    }
                }
                Ok(Arc::new(
                    self.get("/api/v2/guild/view", &[("id", guild_id)]).await?,
                ))
            }
            Some(ViewLookup::Lead(guard)) => {
                let data = Arc::new(self.get("/api/v2/guild/view", &[("id", guild_id)]).await?);
                guard.finish(Arc::clone(&data));
                Ok(data)
            }
            None => Ok(Arc::new(
                self.get("/api/v2/guild/view", &[("id", guild_id)]).await?,
            )),
        }
    }

    pub async fn channels(&self, guild_id: &str) -> AppResult<Vec<Channel>> {
        let view = self.guild_view(guild_id, VIEW_CHANNELS).await?;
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
        let data = self.guild_view(guild_id, VIEW_ACCESS).await?;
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
        session: Option<&str>,
    ) -> AppResult<MemberPage> {
        let p = page.max(1);
        let offset = (u64::from(p - 1) * 50).to_string();
        let mut q = vec![("offset", offset.as_str()), ("perPage", "50")];
        if let Some(c) = channel_id.filter(|s| !s.is_empty()) {
            q.push(("c", c));
        }
        let path = format!("/api/v2/guilds/users-v2/{guild_id}");
        let sid = session.filter(|s| !s.is_empty());
        let data = match sid {
            Some(sid) => self.get_with_session(&path, &q, sid).await?,
            None => self.get(&path, &q).await?,
        };
        let mut parsed = MemberPage::from_raw(&data).map_err(AppError::Format)?;
        parsed.page = p;
        Ok(parsed)
    }

    pub async fn games(&self) -> AppResult<Value> {
        self.get("/api/v2/games", &()).await
    }

    pub async fn upsert_custom_game(
        &self,
        name: &str,
        process_name: &str,
        start_time: i64,
    ) -> AppResult<Value> {
        self.post(
            "/api/v2/games",
            &json!({
                "name": name,
                "process_name": process_name,
                "start_time": start_time,
            }),
        )
        .await
    }

    pub async fn set_custom_game_hidden(&self, game_id: i64, hidden: bool) -> AppResult<()> {
        self.post(
            "/api/v3/game/set-custom-info-hidden",
            &json!({
                "game_id": game_id.to_string(),
                "hidden": hidden,
            }),
        )
        .await
        .map(drop)
    }

    pub async fn delete_custom_game(&self, game_id: i64) -> AppResult<()> {
        let path = format!("/api/v2/games/{game_id}");
        self.delete(&path).await.map(drop)
    }

    pub async fn set_game_activity(&self, game_id: i64, session: &str) -> AppResult<()> {
        let path = format!("/api/v2/games/activity/{game_id}");
        self.patch_with_session(&path, session).await.map(drop)
    }

    pub async fn set_music_activity(
        &self,
        software: &str,
        singer: &str,
        music_name: &str,
        session: &str,
    ) -> AppResult<()> {
        self.post_with_session(
            "/api/v2/games/music-activity",
            &json!({
                "software": software,
                "singer": singer,
                "music_name": music_name,
            }),
            session,
        )
        .await
        .map(drop)
    }

    pub async fn clear_music_activity(&self, session: &str) -> AppResult<()> {
        self.post_with_session("/api/v2/games/music-activity", &json!({}), session)
            .await
            .map(drop)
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
