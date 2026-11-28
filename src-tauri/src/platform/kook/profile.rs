use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use serde_json::Value;

use super::super::music::music_platform_icon;
use super::super::{
    ActivityKind, GuildAccess, Platform, UserProfile, UserProfileActivity, UserProfileGuild,
    UserProfileRole,
};
use crate::commands::{AppState, api_from, expire, lock};
use crate::error::{AppError, AppResult};
use crate::kook::api::Api;
use crate::kook::model::{id_str, is_mobile_os};

fn trim_str(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_owned()
}

fn raw_str(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_default()
        .to_owned()
}

fn int_of(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn safe_https_url(raw: &str) -> String {
    let s = raw.trim();
    if s.starts_with("https://") {
        s.to_owned()
    } else {
        String::new()
    }
}

fn first_non_empty(primary: String, fallback: String) -> String {
    if primary.is_empty() {
        fallback
    } else {
        primary
    }
}

fn first_https_url(primary: &str, fallback: &str) -> String {
    first_non_empty(safe_https_url(primary), safe_https_url(fallback))
}

fn normalize_timestamp_ms(raw: Option<i64>) -> Option<i64> {
    let ts = raw.filter(|&v| v > 0)?;
    if ts < 10_000_000_000 {
        ts.checked_mul(1000)
    } else {
        Some(ts)
    }
}

fn is_game_hidden(v: Option<&Value>) -> bool {
    v.and_then(|root| root.get("game"))
        .and_then(|g| g.get("hidden"))
        .and_then(Value::as_bool)
        == Some(true)
}

fn parse_kook_activity(detail: &Value, panel: Option<&Value>) -> Option<UserProfileActivity> {
    let game_hidden = is_game_hidden(Some(detail)) || is_game_hidden(panel);
    let detail_game = (!game_hidden)
        .then(|| detail.get("game").filter(|g| g.is_object()))
        .flatten();
    let panel_game = (!game_hidden)
        .then(|| panel.and_then(|p| p.get("game")).filter(|g| g.is_object()))
        .flatten();

    if let Some(primary) = detail_game.or(panel_game) {
        let secondary = if detail_game.is_some() {
            panel_game
        } else {
            None
        };
        let name = first_non_empty(
            trim_str(primary, "name"),
            secondary.map_or_else(String::new, |g| trim_str(g, "name")),
        );
        if !name.is_empty() {
            let game_type =
                int_of(primary.get("game_type")).or_else(|| int_of(secondary?.get("game_type")));
            let kind = if game_type == Some(6) {
                ActivityKind::Application
            } else {
                ActivityKind::Game
            };
            let icon = first_https_url(
                &trim_str(primary, "icon"),
                &secondary.map_or_else(String::new, |g| trim_str(g, "icon")),
            );
            let elapsed = first_non_empty(
                secondary.map_or_else(String::new, |g| trim_str(g, "desc")),
                trim_str(primary, "desc"),
            );
            let started_at = normalize_timestamp_ms(
                int_of(primary.get("start_time"))
                    .or_else(|| secondary.and_then(|g| int_of(g.get("start_time")))),
            );
            return Some(UserProfileActivity {
                kind,
                name,
                detail: String::new(),
                icon,
                elapsed,
                started_at,
            });
        }
    }

    if let Some(music) = detail.get("music").filter(|m| m.is_object()) {
        let name = trim_str(music, "music_name");
        if !name.is_empty() {
            return Some(UserProfileActivity {
                kind: ActivityKind::Music,
                name,
                detail: trim_str(music, "singer"),
                icon: music_platform_icon(&trim_str(music, "software")),
                elapsed: String::new(),
                started_at: normalize_timestamp_ms(int_of(music.get("start_time"))),
            });
        }
    }

    None
}

fn parse_role_ids(detail: &Value) -> Vec<i64> {
    let Some(arr) = detail.get("roles").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in arr {
        if let Some(id) = int_of(Some(item)).filter(|&v| v != 0)
            && seen.insert(id)
        {
            out.push(id);
        }
    }
    out
}

fn build_kook_guild(
    user_id: &str,
    guild_id: &str,
    detail: &Value,
    access: Option<&GuildAccess>,
) -> UserProfileGuild {
    let in_guild = detail.get("is_member").and_then(Value::as_bool);
    if in_guild == Some(false) {
        return UserProfileGuild {
            guild_id: guild_id.to_owned(),
            in_guild,
            is_owner: false,
            roles: Vec::new(),
            role_ids: Vec::new(),
            joined_at: None,
        };
    }

    let role_ids = parse_role_ids(detail);
    let joined_at = normalize_timestamp_ms(int_of(detail.get("joined_at")));
    let mut is_owner = false;
    let mut roles = Vec::new();

    if let Some(acc) = access {
        is_owner = !acc.owner_id.is_empty() && acc.owner_id == user_id;
        let by_id: HashMap<i64, _> = acc
            .roles
            .iter()
            .filter(|r| r.id != 0)
            .map(|r| (r.id, r))
            .collect();
        for &rid in &role_ids {
            if let Some(role) = by_id.get(&rid) {
                roles.push(UserProfileRole {
                    id: role.id,
                    name: role.name.clone(),
                    color: role.color,
                    position: role.position,
                });
            }
        }
        roles.sort_by_key(|r| (r.position, r.id));
    }

    UserProfileGuild {
        guild_id: guild_id.to_owned(),
        in_guild,
        is_owner,
        roles,
        role_ids,
        joined_at,
    }
}

pub(super) fn build_kook_profile(
    user_id: &str,
    guild_id: Option<&str>,
    detail: &Value,
    panel: Option<&Value>,
    access: Option<&GuildAccess>,
) -> AppResult<UserProfile> {
    if !detail.is_object() {
        return Err(AppError::Format("用户资料格式异常".into()));
    }

    let id = id_str(detail.get("id")).unwrap_or_else(|| user_id.trim().to_owned());
    let username = first_non_empty(
        trim_str(detail, "username"),
        panel.map_or_else(String::new, |p| trim_str(p, "username")),
    );
    let nickname = trim_str(detail, "nickname");
    let identify_num = first_non_empty(
        trim_str(detail, "identify_num"),
        panel.map_or_else(String::new, |p| trim_str(p, "identify_num")),
    );
    let public_id = if identify_num.is_empty() {
        String::new()
    } else {
        format!("#{identify_num}")
    };
    let avatar = first_https_url(
        &trim_str(detail, "avatar"),
        &panel.map_or_else(String::new, |p| trim_str(p, "avatar")),
    );
    let banner = first_https_url(
        &trim_str(detail, "banner"),
        &panel.map_or_else(String::new, |p| trim_str(p, "banner")),
    );
    let online = detail
        .get("online")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mobile_online = online && is_mobile_os(&trim_str(detail, "os"));
    let bot = detail.get("bot").and_then(Value::as_bool).unwrap_or(false);
    let system = detail
        .get("is_sys")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let deleted = int_of(detail.get("status")) == Some(10);
    let bio = first_non_empty(
        panel.map_or_else(String::new, |p| raw_str(p, "desc")),
        raw_str(detail, "desc"),
    );
    let joined_platform_text = panel.map_or_else(String::new, |p| trim_str(p, "joined_duration"));
    let activity = online.then(|| parse_kook_activity(detail, panel)).flatten();
    let guild = guild_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|gid| build_kook_guild(&id, gid, detail, access));

    Ok(UserProfile {
        id,
        platform: Platform::Kook,
        username,
        nickname,
        identify_num,
        public_id,
        avatar,
        banner,
        online,
        mobile_online,
        bot,
        system,
        deleted,
        bio,
        region: String::new(),
        joined_platform_text,
        activity,
        guild,
    })
}

pub(super) async fn fetch_kook_profile_with_api(
    api: &Api,
    user_id: &str,
    guild_id: Option<&str>,
    access: Option<&GuildAccess>,
) -> AppResult<UserProfile> {
    let gid = guild_id.map(str::trim).filter(|s| !s.is_empty());
    let (detail_res, panel_res) = tokio::join!(
        api.user_detail(user_id, gid),
        api.personal_panel(user_id, gid)
    );
    if let Err(AppError::Unauthorized(msg)) = &detail_res {
        return Err(AppError::Unauthorized(msg.clone()));
    }
    if let Err(AppError::Unauthorized(msg)) = &panel_res {
        return Err(AppError::Unauthorized(msg.clone()));
    }
    let detail = match detail_res {
        Ok(v) => v,
        Err(AppError::Api {
            code: 40001,
            message,
        }) => {
            let text = if message.trim().is_empty() {
                "未找到该用户".into()
            } else {
                message
            };
            return Err(AppError::Other(text));
        }
        Err(e) => return Err(e),
    };
    let panel = match panel_res {
        Ok(v) => Some(v),
        Err(e) => {
            log::warn!("获取 KOOK 用户详情面板失败：{e}");
            None
        }
    };
    build_kook_profile(user_id, gid, &detail, panel.as_ref(), access)
}

pub(super) async fn user_profile(
    state: &Mutex<AppState>,
    user_id: &str,
    guild_id: Option<&str>,
) -> AppResult<UserProfile> {
    let api = api_from(state)?;
    let token = api.token().unwrap_or_default().to_owned();
    let gid = guild_id.map(str::trim).filter(|s| !s.is_empty());
    let access = match gid {
        Some(g) => lock(state)?.gate.access_of(g),
        None => None,
    };
    let res = fetch_kook_profile_with_api(&api, user_id, gid, access.as_ref()).await;
    if matches!(res, Err(AppError::Unauthorized(_))) {
        expire(state, &token);
    }
    res
}
