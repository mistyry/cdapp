use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::super::cache::OopzCache;
use super::OopzApi;
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OopzMemberItem {
    pub uid: String,
    pub name: String,
    pub nickname: String,
    pub pid: String,
    pub avatar: String,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OopzChannelSetting {
    pub channel: String,
    pub area_id: String,
    pub group_id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub channel_type: String,
    pub member_public: bool,
    pub voice_control_enabled: bool,
    pub text_control_enabled: bool,
    pub article_control_enabled: bool,
    pub voice_roles: Vec<i64>,
    pub text_roles: Vec<i64>,
    pub article_roles: Vec<i64>,
    pub text_gap_second: i64,
    pub article_gap_second: i64,
    pub comment_gap_second: i64,
    pub voice_quality: String,
    pub voice_delay: String,
    pub max_member: i64,
    pub secret: bool,
    pub access_control_enabled: bool,
    pub accessible_roles: Vec<i64>,
    pub accessible_members: Vec<String>,
    pub accessible_member_items: Vec<OopzMemberItem>,
    pub has_password: bool,
    pub password: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OopzChannelSettingEdit {
    pub area: String,
    pub channel: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub text_gap_second: Option<i64>,
    #[serde(default)]
    pub article_gap_second: Option<i64>,
    #[serde(default)]
    pub comment_gap_second: Option<i64>,
    #[serde(default)]
    pub voice_quality: Option<String>,
    #[serde(default)]
    pub voice_delay: Option<String>,
    #[serde(default)]
    pub max_member: Option<i64>,
    #[serde(default)]
    pub member_public: Option<bool>,
    #[serde(default)]
    pub voice_control_enabled: Option<bool>,
    #[serde(default)]
    pub text_control_enabled: Option<bool>,
    #[serde(default)]
    pub article_control_enabled: Option<bool>,
    #[serde(default)]
    pub text_roles: Option<Vec<i64>>,
    #[serde(default)]
    pub voice_roles: Option<Vec<i64>>,
    #[serde(default)]
    pub article_roles: Option<Vec<i64>>,
    #[serde(default)]
    pub access_control_enabled: Option<bool>,
    #[serde(default)]
    pub accessible_roles: Option<Vec<i64>>,
    #[serde(default)]
    pub accessible_members: Option<Vec<String>>,
    #[serde(default)]
    pub has_password: Option<bool>,
    #[serde(default)]
    pub password: Option<String>,
}

pub(super) fn str_of(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn bool_of(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn int_of(v: &Value, key: &str) -> i64 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

fn id_vec(v: &Value, key: &str) -> Vec<i64> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|x| match x {
                    Value::Number(n) => n.as_i64(),
                    Value::String(s) => s.trim().parse().ok(),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn str_vec(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().filter(|s| !s.is_empty()).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn parse_setting_raw(v: &Value) -> AppResult<OopzChannelSetting> {
    if !v.is_object() {
        return Err(AppError::Format("频道设置响应格式异常".into()));
    }
    let voice_quality = {
        let s = str_of(v, "voiceQuality");
        if s.is_empty() { "64k".into() } else { s }
    };
    let voice_delay = {
        let s = str_of(v, "voiceDelay");
        if s.is_empty() { "LOW".into() } else { s }
    };
    Ok(OopzChannelSetting {
        channel: str_of(v, "channel"),
        area_id: str_of(v, "areaId"),
        group_id: str_of(v, "groupId"),
        name: str_of(v, "name"),
        channel_type: str_of(v, "type"),
        member_public: bool_of(v, "memberPublic"),
        voice_control_enabled: bool_of(v, "voiceControlEnabled"),
        text_control_enabled: bool_of(v, "textControlEnabled"),
        article_control_enabled: bool_of(v, "articleControlEnabled"),
        voice_roles: id_vec(v, "voiceRoles"),
        text_roles: id_vec(v, "textRoles"),
        article_roles: id_vec(v, "articleRoles"),
        text_gap_second: int_of(v, "textGapSecond"),
        article_gap_second: int_of(v, "articleGapSecond"),
        comment_gap_second: int_of(v, "commentGapSecond"),
        voice_quality,
        voice_delay,
        max_member: int_of(v, "maxMember"),
        secret: bool_of(v, "secret"),
        access_control_enabled: bool_of(v, "accessControlEnabled"),
        accessible_roles: id_vec(v, "accessibleRoles"),
        accessible_members: str_vec(v, "accessibleMembers"),
        accessible_member_items: Vec::new(),
        has_password: bool_of(v, "hasPassword"),
        password: str_of(v, "password"),
    })
}

fn validate_voice_password(password: &str) -> AppResult<()> {
    let bytes = password.as_bytes();
    if !(1..=15).contains(&bytes.len()) || !bytes.iter().all(u8::is_ascii_digit) {
        return Err(AppError::Other("频道密码须为 1 到 15 位数字".into()));
    }
    Ok(())
}

pub(super) fn validate_edit_req(
    req: &OopzChannelSettingEdit,
    current: &OopzChannelSetting,
) -> AppResult<()> {
    if let Some(name) = req.name.as_deref() {
        super::channel::validate_name(name, "频道名称")?;
    }
    for gap in [
        req.text_gap_second,
        req.article_gap_second,
        req.comment_gap_second,
    ]
    .into_iter()
    .flatten()
    {
        if gap < 0 {
            return Err(AppError::Other("慢速间隔不能为负数".into()));
        }
    }
    if current.channel_type.eq_ignore_ascii_case("VOICE")
        && let Some(max_member) = req.max_member
        && !(1..=100).contains(&max_member)
    {
        return Err(AppError::Other("语音频道人数上限须在 1 到 100 之间".into()));
    }
    let effective_has_password = req.has_password.unwrap_or(current.has_password);
    if effective_has_password {
        if !current.channel_type.eq_ignore_ascii_case("VOICE") {
            return Err(AppError::Other("仅语音频道支持设置密码".into()));
        }
        let effective_password = req.password.as_deref().unwrap_or(current.password.as_str());
        validate_voice_password(effective_password)?;
    }
    Ok(())
}

fn insert_access_and_article_fields(
    map: &mut Map<String, Value>,
    req: &OopzChannelSettingEdit,
    cur: &OopzChannelSetting,
) {
    let access_control_enabled = req
        .access_control_enabled
        .unwrap_or(cur.access_control_enabled);
    let has_password = req.has_password.unwrap_or(cur.has_password);
    let secret = access_control_enabled || has_password;
    let password = if has_password {
        req.password.clone().unwrap_or_else(|| cur.password.clone())
    } else {
        String::new()
    };
    map.insert("accessControlEnabled".into(), json!(access_control_enabled));
    map.insert(
        "accessible".into(),
        json!(
            req.accessible_roles
                .as_ref()
                .unwrap_or(&cur.accessible_roles)
        ),
    );
    map.insert(
        "accessibleMembers".into(),
        json!(
            req.accessible_members
                .as_ref()
                .unwrap_or(&cur.accessible_members)
        ),
    );
    map.insert("secret".into(), json!(secret));
    map.insert("hasPassword".into(), json!(has_password));
    map.insert("password".into(), Value::String(password));
    let include_article = cur.channel_type.eq_ignore_ascii_case("ARTICLE")
        || req.article_control_enabled.is_some()
        || req.article_roles.is_some()
        || req.article_gap_second.is_some()
        || req.comment_gap_second.is_some();
    if include_article {
        map.insert(
            "articleControlEnabled".into(),
            json!(
                req.article_control_enabled
                    .unwrap_or(cur.article_control_enabled)
            ),
        );
        map.insert(
            "articleRoles".into(),
            json!(req.article_roles.as_ref().unwrap_or(&cur.article_roles)),
        );
        map.insert(
            "articleGapSecond".into(),
            json!(req.article_gap_second.unwrap_or(cur.article_gap_second)),
        );
        map.insert(
            "commentGapSecond".into(),
            json!(req.comment_gap_second.unwrap_or(cur.comment_gap_second)),
        );
    }
}

pub(super) fn build_edit_payload(req: &OopzChannelSettingEdit, cur: &OopzChannelSetting) -> Value {
    let name = req
        .name
        .as_deref()
        .map_or_else(|| cur.name.clone(), |s| s.trim().to_owned());
    let mut map = Map::new();
    map.insert("area".into(), Value::String(req.area.trim().to_owned()));
    map.insert(
        "channel".into(),
        Value::String(req.channel.trim().to_owned()),
    );
    map.insert("name".into(), Value::String(name));
    map.insert(
        "textGapSecond".into(),
        json!(req.text_gap_second.unwrap_or(cur.text_gap_second)),
    );
    map.insert(
        "voiceQuality".into(),
        Value::String(
            req.voice_quality
                .clone()
                .unwrap_or_else(|| cur.voice_quality.clone()),
        ),
    );
    map.insert(
        "voiceDelay".into(),
        Value::String(
            req.voice_delay
                .clone()
                .unwrap_or_else(|| cur.voice_delay.clone()),
        ),
    );
    map.insert(
        "maxMember".into(),
        json!(req.max_member.unwrap_or(cur.max_member)),
    );
    map.insert(
        "memberPublic".into(),
        json!(req.member_public.unwrap_or(cur.member_public)),
    );
    map.insert(
        "voiceControlEnabled".into(),
        json!(
            req.voice_control_enabled
                .unwrap_or(cur.voice_control_enabled)
        ),
    );
    map.insert(
        "textControlEnabled".into(),
        json!(req.text_control_enabled.unwrap_or(cur.text_control_enabled)),
    );
    map.insert(
        "textRoles".into(),
        json!(req.text_roles.as_ref().unwrap_or(&cur.text_roles)),
    );
    map.insert(
        "voiceRoles".into(),
        json!(req.voice_roles.as_ref().unwrap_or(&cur.voice_roles)),
    );
    insert_access_and_article_fields(&mut map, req, cur);
    Value::Object(map)
}

impl OopzApi {
    async fn fetch_setting_raw(&self, channel: &str) -> AppResult<OopzChannelSetting> {
        let ch = channel.trim();
        if ch.is_empty() {
            return Err(AppError::Other("频道 ID 不能为空".into()));
        }
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("channel", ch)
            .finish();
        let target = format!("/area/v3/channel/setting/info?{query}");
        let raw = self.send_json(Method::GET, &target, None).await?;
        parse_setting_raw(&raw)
    }

    pub(crate) async fn channel_setting_info(
        &self,
        cache: &OopzCache,
        area: Option<&str>,
        channel: &str,
    ) -> AppResult<OopzChannelSetting> {
        let mut setting = self.fetch_setting_raw(channel).await?;
        let resolved_area = area
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| (!setting.area_id.is_empty()).then(|| setting.area_id.clone()))
            .or_else(|| cache.area_of_channel(channel));
        if setting.area_id.is_empty()
            && let Some(a) = resolved_area.as_ref()
        {
            setting.area_id.clone_from(a);
        }
        setting.accessible_member_items = self
            .hydrate_member_items(cache, resolved_area.as_deref(), &setting.accessible_members)
            .await;
        Ok(setting)
    }

    pub(crate) async fn channel_setting_edit(
        &self,
        cache: &OopzCache,
        req: &OopzChannelSettingEdit,
    ) -> AppResult<OopzChannelSetting> {
        if req.area.trim().is_empty() {
            return Err(AppError::Other("域 ID 不能为空".into()));
        }
        if req.channel.trim().is_empty() {
            return Err(AppError::Other("频道 ID 不能为空".into()));
        }
        let current = self.fetch_setting_raw(&req.channel).await?;
        validate_edit_req(req, &current)?;
        let payload = build_edit_payload(req, &current);
        let body = serde_json::to_string(&payload)?;
        self.send_json(Method::POST, "/area/v3/channel/setting/edit", Some(&body))
            .await?;
        self.channel_setting_info(cache, Some(req.area.trim()), req.channel.trim())
            .await
    }
}
