use std::cmp::Reverse;
use std::collections::HashSet;
use std::sync::Mutex;

use serde_json::Value;

use super::super::music::music_platform_icon;
use super::super::{
    ActivityKind, Platform, UserProfile, UserProfileActivity, UserProfileGuild, UserProfileRole,
};
use super::parse::{bool_field, build_nickname_map, int_field, parse_person_flags, str_field};
use crate::commands::{AppState, expire_oopz, oopz_api_and_cache};
use crate::error::{AppError, AppResult};
use crate::oopz::api::OopzApi;
use crate::oopz::cache::{CachedPerson, OopzCache};

fn safe_https_url(raw: &str) -> String {
    let s = raw.trim();
    if s.starts_with("https://") {
        s.to_owned()
    } else {
        String::new()
    }
}

fn oopz_custom_banner(raw: &str) -> String {
    let url = safe_https_url(raw);
    if url.is_empty() {
        return String::new();
    }
    let path = url.split('?').next().unwrap_or(&url).to_ascii_lowercase();
    if path.contains("/default/") || path.contains("default_background") {
        return String::new();
    }
    url
}

fn format_oopz_elapsed(seconds: Option<i64>) -> String {
    let Some(secs) = seconds.filter(|&s| s > 0) else {
        return String::new();
    };
    if secs < 60 {
        return "不足 1 分钟".into();
    }
    let mins = secs / 60;
    if mins < 60 {
        return format!("已持续 {mins} 分钟");
    }
    let hours = mins / 60;
    let rem = mins % 60;
    if rem == 0 {
        format!("已持续 {hours} 小时")
    } else {
        format!("已持续 {hours} 小时 {rem} 分钟")
    }
}

fn parse_oopz_activity(person: &Value) -> Option<UserProfileActivity> {
    let display = str_field(person, "displayType").trim().to_ascii_uppercase();
    let playing_state = str_field(person, "playingState").trim().to_owned();
    let music_state = str_field(person, "musicState").trim().to_owned();
    let song_state = str_field(person, "songState").trim().to_owned();
    let talk_room = str_field(person, "talkRoomName").trim().to_owned();
    let elapsed = format_oopz_elapsed(int_field(person, "playingTime"));

    if display == "MUSIC" || (display.is_empty() && !song_state.is_empty()) {
        let name = if song_state.is_empty() {
            playing_state.clone()
        } else {
            song_state
        };
        if !name.is_empty() {
            let icon = music_platform_icon(&music_state);
            return Some(UserProfileActivity {
                kind: ActivityKind::Music,
                name,
                detail: music_state,
                icon,
                elapsed,
                started_at: None,
            });
        }
    }

    if (display == "GAME" || display.is_empty()) && !playing_state.is_empty() {
        return Some(UserProfileActivity {
            kind: ActivityKind::Game,
            name: playing_state,
            detail: String::new(),
            icon: safe_https_url(&str_field(person, "playingGameImage")),
            elapsed,
            started_at: None,
        });
    }

    if display == "TALK_ROOM" {
        let name = if playing_state.is_empty() {
            talk_room
        } else {
            playing_state
        };
        if !name.is_empty() {
            return Some(UserProfileActivity {
                kind: ActivityKind::TalkRoom,
                name,
                detail: String::new(),
                icon: String::new(),
                elapsed,
                started_at: None,
            });
        }
    }

    None
}

fn build_oopz_guild(guild_id: &str, area_detail: &Value) -> UserProfileGuild {
    let mut seen = HashSet::new();
    let mut roles = Vec::new();
    if let Some(list) = area_detail.get("list").and_then(Value::as_array) {
        for item in list {
            let Some(id) = int_field(item, "roleID").filter(|&v| v > 0) else {
                continue;
            };
            let name = str_field(item, "name").trim().to_owned();
            if name.is_empty() || !seen.insert(id) {
                continue;
            }
            let position = int_field(item, "sort").unwrap_or(0);
            roles.push(UserProfileRole {
                id,
                name,
                color: 0,
                position,
            });
        }
    }
    roles.sort_by_key(|r| (Reverse(r.position), r.id));
    let is_owner = roles.iter().any(|r| r.position >= 99_999);
    let role_ids = roles.iter().map(|r| r.id).collect();
    UserProfileGuild {
        guild_id: guild_id.to_owned(),
        in_guild: None,
        is_owner,
        roles,
        role_ids,
        joined_at: None,
    }
}

fn cached_person_from_detail(person: &Value, profile: &UserProfile) -> Option<CachedPerson> {
    if profile.id.is_empty() || profile.username.is_empty() {
        return None;
    }
    let pid = str_field(person, "pid").trim().to_owned();
    let raw_common = str_field(person, "userCommonId").trim().to_owned();
    let common_id = if raw_common.is_empty() {
        pid.clone()
    } else {
        raw_common
    };
    Some(CachedPerson {
        uid: profile.id.clone(),
        pid,
        common_id,
        name: profile.username.clone(),
        avatar: profile.avatar.clone(),
        bot: profile.bot,
        system: profile.system,
    })
}

pub(super) fn build_oopz_profile(
    user_id: &str,
    guild_id: Option<&str>,
    person: &Value,
    area_detail: Option<&Value>,
    nickname: String,
) -> AppResult<UserProfile> {
    if !person.is_object() {
        return Err(AppError::Other("未找到该用户".into()));
    }
    let raw_id = str_field(person, "uid");
    let id = if raw_id.is_empty() {
        user_id.trim().to_owned()
    } else {
        raw_id
    };
    let username = str_field(person, "name").trim().to_owned();
    let pid_primary = str_field(person, "pid").trim().to_owned();
    let pid = if pid_primary.is_empty() {
        str_field(person, "userCommonId").trim().to_owned()
    } else {
        pid_primary
    };
    let status = str_field(person, "status");
    let online = bool_field(person, "online");
    let (bot, system) = parse_person_flags(person);
    let deleted = status.eq_ignore_ascii_case("DELETED");
    let activity = online.then(|| parse_oopz_activity(person)).flatten();
    let guild = guild_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|gid| area_detail.map(|detail| build_oopz_guild(gid, detail)));

    Ok(UserProfile {
        id,
        platform: Platform::Oopz,
        username,
        nickname,
        identify_num: pid.clone(),
        public_id: pid,
        avatar: safe_https_url(&str_field(person, "avatar")),
        banner: oopz_custom_banner(&str_field(person, "banner")),
        online,
        mobile_online: false,
        bot,
        system,
        deleted,
        bio: str_field(person, "introduction").trim().to_owned(),
        region: str_field(person, "ipAddress").trim().to_owned(),
        joined_platform_text: String::new(),
        activity,
        guild,
    })
}

pub(super) async fn fetch_oopz_profile_with_api_and_cache(
    api: &OopzApi,
    cache: Option<&OopzCache>,
    user_id: &str,
    guild_id: Option<&str>,
) -> AppResult<UserProfile> {
    let uid = user_id.trim();
    if uid.is_empty() {
        return Err(AppError::Format("用户 ID 无效".into()));
    }
    let gid = guild_id.map(str::trim).filter(|s| !s.is_empty());
    let (person_res, area_res, nick_res) = if let Some(area_id) = gid {
        let uids = [uid.to_owned()];
        let (p, a, n) = tokio::join!(
            api.person_detail(uid),
            api.area_user_detail(area_id, uid),
            api.user_area_nicknames(area_id, &uids)
        );
        (p, Some(a), Some(n))
    } else {
        (api.person_detail(uid).await, None, None)
    };

    if let Err(AppError::Unauthorized(msg)) = &person_res {
        return Err(AppError::Unauthorized(msg.clone()));
    }
    if let Some(Err(AppError::Unauthorized(msg))) = &area_res {
        return Err(AppError::Unauthorized(msg.clone()));
    }
    if let Some(Err(AppError::Unauthorized(msg))) = &nick_res {
        return Err(AppError::Unauthorized(msg.clone()));
    }

    let person = person_res?;
    let area_detail = match area_res {
        Some(Ok(v)) => Some(v),
        Some(Err(e)) => {
            log::warn!("获取 OOPZ 域成员身份组失败：{e}");
            None
        }
        None => None,
    };
    let nickname = match nick_res {
        Some(Ok(v)) => build_nickname_map(Some(v)).remove(uid).unwrap_or_default(),
        Some(Err(e)) => {
            log::warn!("获取 OOPZ 域成员昵称失败：{e}");
            String::new()
        }
        None => String::new(),
    };

    let profile = build_oopz_profile(uid, gid, &person, area_detail.as_ref(), nickname)?;
    if let Some(c) = cache
        && let Some(cached) = cached_person_from_detail(&person, &profile)
    {
        c.remember_person_missing(cached);
    }
    Ok(profile)
}

#[cfg(test)]
pub(super) async fn fetch_oopz_profile_with_api(
    api: &OopzApi,
    user_id: &str,
    guild_id: Option<&str>,
) -> AppResult<UserProfile> {
    fetch_oopz_profile_with_api_and_cache(api, None, user_id, guild_id).await
}

pub(super) async fn user_profile(
    state: &Mutex<AppState>,
    user_id: &str,
    guild_id: Option<&str>,
) -> AppResult<UserProfile> {
    let (api, cache, cred) = oopz_api_and_cache(state)?;
    let res = fetch_oopz_profile_with_api_and_cache(&api, Some(&cache), user_id, guild_id).await;
    if matches!(res, Err(AppError::Unauthorized(_))) {
        expire_oopz(state, &cred.uid, &cred.signature);
    }
    res
}
