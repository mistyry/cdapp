use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::super::cache::OopzCache;
use super::OopzApi;
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OopzChannelCreateReq {
    pub area: String,
    pub name: String,
    #[serde(rename = "type")]
    pub channel_type: String,
    #[serde(default)]
    pub group_id: Option<String>,
    #[serde(default)]
    pub max_member: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OopzChannelDragGroup {
    pub group_id: String,
    pub channels: Vec<String>,
}

pub(super) const MAX_NAME_CHARS: usize = 20;

fn require_non_empty<'a>(raw: &'a str, label: &str) -> AppResult<&'a str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Other(format!("{label}不能为空")));
    }
    Ok(trimmed)
}

pub(super) fn validate_name<'a>(raw: &'a str, label: &str) -> AppResult<&'a str> {
    let trimmed = require_non_empty(raw, label)?;
    if trimmed.chars().count() > MAX_NAME_CHARS {
        return Err(AppError::Other(format!(
            "{label}不能超过 {MAX_NAME_CHARS} 个字符"
        )));
    }
    Ok(trimmed)
}

fn extract_id(data: &Value) -> Option<String> {
    match data {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        Value::Object(map) => map
            .get("id")
            .or_else(|| map.get("channel"))
            .or_else(|| map.get("groupId"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        _ => None,
    }
}

pub(crate) fn find_system_group_id_in_slice(groups: &[&Value]) -> Option<String> {
    let extract_gid = |g: &Value| {
        g.get("id")
            .or_else(|| g.get("groupId"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let mut has_system = false;
    for g in groups {
        if g.get("system").and_then(Value::as_bool) == Some(true) {
            has_system = true;
            if let Some(id) = extract_gid(g) {
                return Some(id);
            }
        }
    }
    if has_system {
        return None;
    }
    for g in groups {
        if g.get("name").and_then(Value::as_str) == Some("无分类")
            && let Some(id) = extract_gid(g)
        {
            return Some(id);
        }
    }
    None
}

pub(crate) fn find_system_group_id(groups: &Value) -> Option<String> {
    let arr = groups.as_array()?;
    let refs: Vec<&Value> = arr.iter().collect();
    find_system_group_id_in_slice(&refs)
}

impl OopzApi {
    pub(crate) async fn resolve_system_group(
        &self,
        cache: &OopzCache,
        area: &str,
    ) -> AppResult<String> {
        let area = require_non_empty(area, "域 ID")?;
        if let Some(id) = cache.system_group(area) {
            return Ok(id);
        }
        let raw = self.area_channels(area).await?;
        let sys_id = find_system_group_id(&raw)
            .ok_or_else(|| AppError::Format("未找到系统无分类分组".into()))?;
        cache.set_system_group(area, &sys_id);
        Ok(sys_id)
    }

    pub(crate) async fn create_group(&self, area: &str, name: &str) -> AppResult<String> {
        let area = require_non_empty(area, "域 ID")?;
        let name = validate_name(name, "分类名称")?;
        let body = serde_json::to_string(&json!({ "area": area, "name": name }))?;
        let data = self
            .send_json(
                Method::POST,
                "/client/v1/area/v1/group/v1/create",
                Some(&body),
            )
            .await?;
        extract_id(&data).ok_or_else(|| AppError::Format("创建分类响应缺少分组 ID".into()))
    }

    pub(crate) async fn rename_group(
        &self,
        area: &str,
        group_id: &str,
        name: &str,
    ) -> AppResult<()> {
        let area = require_non_empty(area, "域 ID")?;
        let group_id = require_non_empty(group_id, "分类 ID")?;
        let name = validate_name(name, "分类名称")?;
        let body = serde_json::to_string(&json!({
            "area": area,
            "id": group_id,
            "name": name,
        }))?;
        self.send_json(
            Method::PUT,
            "/client/v1/area/v1/group/v1/change",
            Some(&body),
        )
        .await
        .map(drop)
    }

    pub(crate) async fn delete_group(&self, area: &str, group_id: &str) -> AppResult<()> {
        let area = require_non_empty(area, "域 ID")?;
        let group_id = require_non_empty(group_id, "分类 ID")?;
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("id", group_id)
            .append_pair("area", area)
            .finish();
        let target = format!("/client/v1/area/v1/group/v1/delete?{query}");
        self.send_json(Method::DELETE, &target, None)
            .await
            .map(drop)
    }

    pub(crate) async fn drag_groups(
        &self,
        cache: &OopzCache,
        area: &str,
        groups: &[String],
    ) -> AppResult<()> {
        let area = require_non_empty(area, "域 ID")?;
        let sys_gid = self.resolve_system_group(cache, area).await?;
        let mut ordered = Vec::with_capacity(groups.len() + 1);
        ordered.push(sys_gid.clone());
        for raw_gid in groups {
            let gid = raw_gid.trim();
            if !gid.is_empty() && gid != sys_gid && !ordered.iter().any(|x| x == gid) {
                ordered.push(gid.to_owned());
            }
        }
        let body = serde_json::to_string(&json!({
            "area": area,
            "groups": ordered,
        }))?;
        self.send_json(Method::POST, "/area/v2/group/drag", Some(&body))
            .await
            .map(drop)
    }

    pub(crate) async fn create_channel(
        &self,
        cache: &OopzCache,
        req: &OopzChannelCreateReq,
    ) -> AppResult<String> {
        let area = require_non_empty(&req.area, "域 ID")?;
        let name = validate_name(&req.name, "频道名称")?;
        let kind = req.channel_type.trim().to_ascii_uppercase();
        if !matches!(kind.as_str(), "TEXT" | "VOICE" | "ARTICLE") {
            return Err(AppError::Other("不支持的频道类型".into()));
        }
        let group = match req
            .group_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(gid) => gid.to_owned(),
            None => self.resolve_system_group(cache, area).await?,
        };
        let mut payload = Map::new();
        payload.insert("area".into(), Value::String(area.to_owned()));
        payload.insert("name".into(), Value::String(name.to_owned()));
        payload.insert("group".into(), Value::String(group));
        payload.insert("secret".into(), Value::Bool(false));
        payload.insert("type".into(), Value::String(kind.clone()));
        payload.insert("vender".into(), Value::String("TR".into()));
        if kind == "VOICE" {
            let max_member = req.max_member.unwrap_or(50);
            if !(1..=100).contains(&max_member) {
                return Err(AppError::Other("语音频道人数上限须在 1 到 100 之间".into()));
            }
            payload.insert("maxMember".into(), json!(max_member));
        }
        let body = serde_json::to_string(&Value::Object(payload))?;
        let data = self
            .send_json(
                Method::POST,
                "/client/v1/area/v1/channel/v1/create",
                Some(&body),
            )
            .await?;
        extract_id(&data).ok_or_else(|| AppError::Format("创建频道响应缺少频道 ID".into()))
    }

    pub(crate) async fn copy_channel(
        &self,
        area: &str,
        channel: &str,
        name: &str,
    ) -> AppResult<String> {
        let area = require_non_empty(area, "域 ID")?;
        let channel = require_non_empty(channel, "频道 ID")?;
        let name = validate_name(name, "频道名称")?;
        let body = serde_json::to_string(&json!({
            "area": area,
            "channel": channel,
            "name": name,
        }))?;
        let data = self
            .send_json(
                Method::POST,
                "/client/v1/area/v1/channel/v1/copy",
                Some(&body),
            )
            .await?;
        extract_id(&data).ok_or_else(|| AppError::Format("复制频道响应缺少频道 ID".into()))
    }

    pub(crate) async fn delete_channel(&self, area: &str, channel: &str) -> AppResult<()> {
        let area = require_non_empty(area, "域 ID")?;
        let channel = require_non_empty(channel, "频道 ID")?;
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("channel", channel)
            .append_pair("area", area)
            .finish();
        let target = format!("/client/v1/area/v1/channel/v1/delete?{query}");
        self.send_json(Method::DELETE, &target, None)
            .await
            .map(drop)
    }

    pub(crate) async fn drag_channel(
        &self,
        cache: &OopzCache,
        area: &str,
        group_id: Option<&str>,
        channel: &str,
        channels: &[String],
    ) -> AppResult<()> {
        let area = require_non_empty(area, "域 ID")?;
        let channel = require_non_empty(channel, "频道 ID")?;
        let group = match group_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(gid) => gid.to_owned(),
            None => self.resolve_system_group(cache, area).await?,
        };
        let body = serde_json::to_string(&json!({
            "area": area,
            "group": group,
            "channel": channel,
            "channels": channels,
        }))?;
        self.send_json(Method::POST, "/area/v2/channel/drag", Some(&body))
            .await
            .map(drop)
    }

    pub(crate) async fn drag_channels_batch(
        &self,
        cache: &OopzCache,
        area: &str,
        groups: &[OopzChannelDragGroup],
    ) -> AppResult<()> {
        let area = require_non_empty(area, "域 ID")?;
        let mut resolved = Vec::with_capacity(groups.len());
        for g in groups {
            let gid = if g.group_id.trim().is_empty() {
                self.resolve_system_group(cache, area).await?
            } else {
                g.group_id.trim().to_owned()
            };
            resolved.push(json!({
                "groupId": gid,
                "channels": g.channels,
            }));
        }
        let body = serde_json::to_string(&json!({
            "area": area,
            "groups": resolved,
        }))?;
        self.send_json(Method::POST, "/area/v2/channel/drags", Some(&body))
            .await
            .map(drop)
    }
}
