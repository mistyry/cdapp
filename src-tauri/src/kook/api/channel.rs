use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::super::model::{Channel, ChannelKind, Overwrite, UserOverwrite, id_str};
use super::super::perms;
use super::{Api, invalidate_guild_view};
use crate::error::{AppError, AppResult};

pub(super) fn valid_kook_id<'a>(raw: &'a str, label: &str) -> AppResult<&'a str> {
    let trimmed = raw.trim();
    let ok = !trimmed.is_empty()
        && trimmed != "."
        && trimmed != ".."
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !ok {
        return Err(AppError::Other(format!("{label}无效")));
    }
    Ok(trimmed)
}

pub(super) fn int_of(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

pub(super) fn bits_of(v: Option<&Value>) -> u64 {
    int_of(v).and_then(|n| u64::try_from(n).ok()).unwrap_or(0)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KookChannelCreateReq {
    pub guild_id: String,
    pub name: String,
    #[serde(default)]
    pub is_category: bool,
    #[serde(rename = "type", default)]
    pub channel_type: Option<i64>,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub slow_mode: Option<u64>,
    #[serde(default)]
    pub slow_mode_reply: Option<u64>,
    #[serde(default)]
    pub default_layout: Option<i64>,
    #[serde(default)]
    pub sort_order: Option<i64>,
    #[serde(default)]
    pub limit_amount: Option<u64>,
    #[serde(default)]
    pub voice_quality: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub private_role_ids: Vec<i64>,
    #[serde(default)]
    pub private_user_ids: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KookChannelUpdateReq {
    pub channel_id: String,
    #[serde(default)]
    pub guild_id: Option<String>,
    #[serde(default)]
    pub is_category: Option<bool>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub slow_mode: Option<u64>,
    #[serde(default)]
    pub slow_mode_reply: Option<u64>,
    #[serde(default)]
    pub default_layout: Option<i64>,
    #[serde(default)]
    pub sort_order: Option<i64>,
    #[serde(default)]
    pub limit_amount: Option<u64>,
    #[serde(default)]
    pub voice_quality: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub default_display: Option<i64>,
    #[serde(default)]
    pub parent_id: Option<String>,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KookChannelDetail {
    pub id: String,
    pub guild_id: String,
    pub name: String,
    pub kind: ChannelKind,
    pub raw_type: i64,
    pub is_category: bool,
    pub parent_id: Option<String>,
    pub level: i64,
    pub topic: String,
    pub slow_mode: u64,
    pub slow_mode_reply: u64,
    pub default_layout: i64,
    pub sort_order: i64,
    pub limit_amount: u64,
    pub voice_quality: String,
    pub has_password: bool,
    pub is_private: bool,
    pub default_display: i64,
    pub permission_sync: bool,
    pub overwrites: Vec<Overwrite>,
    pub user_overwrites: Vec<UserOverwrite>,
    #[serde(skip)]
    pub has_overwrites_field: bool,
    #[serde(skip)]
    pub has_user_overwrites_field: bool,
}

impl KookChannelDetail {
    pub(super) fn from_raw(v: &Value) -> AppResult<Self> {
        let ch = Channel::from_raw(v)
            .ok_or_else(|| AppError::Format("频道详情响应缺少频道 ID".into()))?;
        let is_category =
            int_of(v.get("is_category")).unwrap_or(0) != 0 || ch.kind == ChannelKind::Category;
        let has_overwrites_field = v.get("permission_overwrites").is_some_and(Value::is_array);
        let has_user_overwrites_field = v.get("permission_users").is_some_and(Value::is_array);
        Ok(Self {
            id: ch.id,
            guild_id: id_str(v.get("guild_id")).unwrap_or_default(),
            name: ch.name,
            kind: ch.kind,
            raw_type: ch.raw_type,
            is_category,
            parent_id: ch.parent_id,
            level: ch.level,
            topic: ch.topic,
            slow_mode: ch.slow_mode,
            slow_mode_reply: ch.slow_mode_reply,
            default_layout: ch.default_layout,
            sort_order: ch.sort_order,
            limit_amount: ch.limit,
            voice_quality: ch.voice_quality,
            has_password: ch.has_password,
            is_private: ch.is_private,
            default_display: int_of(v.get("default_display")).unwrap_or(0),
            permission_sync: ch.permission_sync,
            overwrites: ch.overwrites,
            user_overwrites: ch.user_overwrites,
            has_overwrites_field,
            has_user_overwrites_field,
        })
    }

    #[must_use]
    pub fn to_channel(&self) -> Channel {
        Channel {
            id: self.id.clone(),
            name: self.name.clone(),
            kind: self.kind,
            raw_type: self.raw_type,
            parent_id: self.parent_id.clone(),
            level: self.level,
            limit: self.limit_amount,
            overwrites: self.overwrites.clone(),
            user_overwrites: self.user_overwrites.clone(),
            has_password: self.has_password,
            permission_sync: self.permission_sync,
            users: Vec::new(),
            preview: String::new(),
            secret: false,
            home: false,
            temp: false,
            raw_kind: String::new(),
            topic: self.topic.clone(),
            slow_mode: self.slow_mode,
            slow_mode_reply: self.slow_mode_reply,
            voice_quality: self.voice_quality.clone(),
            default_layout: self.default_layout,
            sort_order: self.sort_order,
            is_private: self.is_private,
            oopz_access: None,
        }
    }
}

fn build_create_body(req: &KookChannelCreateReq) -> AppResult<Value> {
    let guild_id = valid_kook_id(&req.guild_id, "服务器 ID")?;
    let name = req.name.trim();
    if name.is_empty() {
        return Err(AppError::Other("频道名称不能为空".into()));
    }
    let mut map = Map::new();
    map.insert("guild_id".into(), Value::String(guild_id.to_owned()));
    map.insert("name".into(), Value::String(name.to_owned()));
    let as_category = req.is_category || req.channel_type == Some(0);
    if as_category {
        map.insert("is_category".into(), json!(1));
    } else {
        let kind = req.channel_type.unwrap_or(1);
        if !matches!(kind, 1 | 2 | 4) {
            return Err(AppError::Other("不支持的频道类型".into()));
        }
        map.insert("type".into(), json!(kind));
        map.insert("is_category".into(), json!(0));
    }
    if let Some(parent) = req
        .parent_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "0")
    {
        let valid_parent = valid_kook_id(parent, "父分组 ID")?;
        map.insert("parent_id".into(), Value::String(valid_parent.to_owned()));
    }
    if let Some(topic) = req.topic.as_ref() {
        map.insert("topic".into(), Value::String(topic.clone()));
    }
    if let Some(v) = req.slow_mode {
        map.insert("slow_mode".into(), json!(v));
    }
    if let Some(v) = req.slow_mode_reply {
        map.insert("slow_mode_reply".into(), json!(v));
    }
    if let Some(v) = req.default_layout {
        map.insert("default_layout".into(), json!(v));
    }
    if let Some(v) = req.sort_order {
        map.insert("sort_order".into(), json!(v));
    }
    if let Some(v) = req.limit_amount {
        map.insert("limit_amount".into(), json!(v));
    }
    if let Some(v) = req.voice_quality.as_deref().filter(|s| !s.is_empty()) {
        map.insert("voice_quality".into(), Value::String(v.to_owned()));
    }
    if let Some(v) = req.password.as_deref().filter(|s| !s.is_empty()) {
        map.insert("has_password".into(), json!(true));
        map.insert("password".into(), Value::String(v.to_owned()));
    }
    Ok(Value::Object(map))
}

fn build_update_body(req: &KookChannelUpdateReq) -> AppResult<Value> {
    let mut map = Map::new();
    if let Some(is_cat) = req.is_category {
        map.insert("is_category".into(), json!(i64::from(is_cat)));
    }
    if let Some(name) = req.name.as_deref() {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(AppError::Other("频道名称不能为空".into()));
        }
        map.insert("name".into(), Value::String(trimmed.to_owned()));
    }
    if let Some(topic) = req.topic.as_ref() {
        map.insert("topic".into(), Value::String(topic.clone()));
    }
    if let Some(v) = req.slow_mode {
        map.insert("slow_mode".into(), json!(v));
    }
    if let Some(v) = req.slow_mode_reply {
        map.insert("slow_mode_reply".into(), json!(v));
    }
    if let Some(v) = req.default_layout {
        map.insert("default_layout".into(), json!(v));
    }
    if let Some(v) = req.sort_order {
        map.insert("sort_order".into(), json!(v));
    }
    if let Some(v) = req.limit_amount {
        map.insert("limit_amount".into(), json!(v));
    }
    if let Some(v) = req.voice_quality.as_deref() {
        map.insert("voice_quality".into(), Value::String(v.to_owned()));
    }
    if let Some(v) = req.password.as_ref() {
        map.insert("has_password".into(), json!(!v.is_empty()));
        map.insert("password".into(), Value::String(v.clone()));
    }
    if let Some(v) = req.default_display {
        map.insert("default_display".into(), json!(v));
    }
    if let Some(parent) = req.parent_id.as_deref() {
        let p = parent.trim();
        let val = if p.is_empty() || p == "0" {
            "0"
        } else {
            valid_kook_id(p, "父分组 ID")?
        };
        map.insert("parent_id".into(), Value::String(val.to_owned()));
    }
    if map.is_empty() {
        return Err(AppError::Other("没有可保存的频道改动".into()));
    }
    Ok(Value::Object(map))
}

#[allow(clippy::missing_errors_doc)]
impl Api {
    async fn apply_private_overwrites(
        &self,
        channel_id: &str,
        req: &KookChannelCreateReq,
    ) -> AppResult<KookChannelDetail> {
        let mut seen_roles = HashSet::new();
        for &rid in &req.private_role_ids {
            if rid == 0 || !seen_roles.insert(rid) {
                continue;
            }
            self.create_channel_role(channel_id, Some(rid), None, None)
                .await?;
            self.update_channel_role(channel_id, Some(rid), None, perms::VIEW, 0, None)
                .await?;
        }
        let mut seen_users = HashSet::new();
        for uid in &req.private_user_ids {
            let u = uid.trim();
            if u.is_empty() || !seen_users.insert(u.to_owned()) {
                continue;
            }
            self.create_channel_role(channel_id, None, Some(u), None)
                .await?;
            self.update_channel_role(channel_id, None, Some(u), perms::VIEW, 0, None)
                .await?;
        }
        self.update_channel_role(channel_id, Some(0), None, 0, perms::VIEW, None)
            .await?;
        self.channel_detail(channel_id).await
    }

    pub async fn create_channel(&self, req: &KookChannelCreateReq) -> AppResult<KookChannelDetail> {
        let body = build_create_body(req)?;
        invalidate_guild_view(&req.guild_id);
        let raw = self.post_v2("/api/v2/channels", &body).await?;
        let mut detail = KookChannelDetail::from_raw(&raw)?;
        if detail.guild_id.is_empty() {
            detail.guild_id = req.guild_id.trim().to_owned();
        }
        if req.private {
            match self.apply_private_overwrites(&detail.id, req).await {
                Ok(mut refreshed) => {
                    if refreshed.guild_id.is_empty() {
                        refreshed.guild_id.clone_from(&detail.guild_id);
                    }
                    detail = refreshed;
                }
                Err(err) => {
                    let _ = self
                        .delete_channel(&detail.id, Some(&detail.guild_id))
                        .await;
                    invalidate_guild_view(&detail.guild_id);
                    return Err(err);
                }
            }
        }
        invalidate_guild_view(&detail.guild_id);
        Ok(detail)
    }

    pub async fn channel_detail(&self, channel_id: &str) -> AppResult<KookChannelDetail> {
        let cid = valid_kook_id(channel_id, "频道 ID")?;
        let path = format!("/api/v2/channels/{cid}");
        let raw = self.get_v2(&path, &()).await?;
        KookChannelDetail::from_raw(&raw)
    }

    pub async fn update_channel(&self, req: &KookChannelUpdateReq) -> AppResult<KookChannelDetail> {
        let cid = valid_kook_id(&req.channel_id, "频道 ID")?;
        let body = build_update_body(req)?;
        if let Some(gid) = req.guild_id.as_deref() {
            invalidate_guild_view(gid);
        }
        let path = format!("/api/v2/channels/{cid}");
        let raw = self.patch_v2(&path, Some(&body)).await?;
        let detail = KookChannelDetail::from_raw(&raw)?;
        let gid = if detail.guild_id.is_empty() {
            req.guild_id.as_deref().unwrap_or("")
        } else {
            detail.guild_id.as_str()
        };
        invalidate_guild_view(gid);
        Ok(detail)
    }

    pub async fn sort_channel(
        &self,
        channel_id: &str,
        level: i64,
        parent_id: Option<&str>,
        guild_id: Option<&str>,
    ) -> AppResult<KookChannelDetail> {
        let cid = valid_kook_id(channel_id, "频道 ID")?;
        if level < 1 {
            return Err(AppError::Other("排序位置必须大于 0".into()));
        }
        let parent = match parent_id
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "0")
        {
            Some(p) => valid_kook_id(p, "父分组 ID")?,
            None => "0",
        };
        if let Some(gid) = guild_id {
            invalidate_guild_view(gid);
        }
        let path = format!("/api/v2/channels/{cid}");
        let body = json!({ "level": level, "parent_id": parent });
        let raw = self.patch_v2(&path, Some(&body)).await?;
        let detail = KookChannelDetail::from_raw(&raw)?;
        let gid = if detail.guild_id.is_empty() {
            guild_id.unwrap_or("")
        } else {
            detail.guild_id.as_str()
        };
        invalidate_guild_view(gid);
        Ok(detail)
    }

    pub async fn delete_channel(&self, channel_id: &str, guild_id: Option<&str>) -> AppResult<()> {
        let cid = valid_kook_id(channel_id, "频道 ID")?;
        if let Some(gid) = guild_id {
            invalidate_guild_view(gid);
        }
        let path = format!("/api/v2/channels/{cid}");
        self.delete_v2::<Value>(&path, None).await?;
        if let Some(gid) = guild_id {
            invalidate_guild_view(gid);
        }
        Ok(())
    }
}
