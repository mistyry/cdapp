use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use serde_json::{Value, json};

use super::super::{
    ActivityKind, Channel, ChannelUnread, EmojiSet, GuildAccess, Member, MemberActivity, MemberPage,
};
use super::parse::{
    attach_voice_users, build_nickname_map, build_person_map, cache_person_map, int_field,
    parse_area_access, parse_area_channels, parse_subscribed_areas, str_field,
};
use crate::commands::{AppState, expire_oopz, lock, oopz_api_and_cache, with_oopz, with_oopz_api};
use crate::error::{AppError, AppResult};
use crate::oopz::cache::CachedPerson;
use crate::oopz::gateway::timestamp_to_ms;

pub(super) async fn resolve_area_id(
    state: &Mutex<AppState>,
    channel_id: &str,
    explicit_guild: Option<&str>,
) -> AppResult<String> {
    if let Some(g) = explicit_guild.filter(|s| !s.is_empty()) {
        return Ok(g.to_owned());
    }
    let cached = {
        let s = lock(state)?;
        s.oopz.as_ref().ok_or(AppError::NotLoggedIn)?;
        s.oopz_cache.area_of_channel(channel_id)
    };
    if let Some(area) = cached {
        return Ok(area);
    }
    channel_guild(state, channel_id).await
}

pub(super) async fn me(state: &Mutex<AppState>) -> AppResult<Value> {
    let uid = lock(state)?
        .oopz
        .as_ref()
        .ok_or(AppError::NotLoggedIn)?
        .cred
        .uid
        .clone();
    let (profile, cache) = with_oopz(state, move |api, cache, _| async move {
        let profile = api.self_detail(&uid).await?;
        Ok((profile, cache))
    })
    .await?;
    cache.remember_person(CachedPerson {
        uid: profile.uid.clone(),
        pid: profile.pid.clone(),
        common_id: profile.pid.clone(),
        name: profile.name.clone(),
        avatar: profile.avatar.clone(),
    });
    Ok(json!({
        "id": profile.uid,
        "username": profile.name,
        "nickname": profile.name,
        "identify_num": profile.pid,
        "pid": profile.pid,
        "avatar": profile.avatar,
        "platform": "oopz"
    }))
}

pub(super) async fn guilds(state: &Mutex<AppState>) -> AppResult<Value> {
    let (data, cache) = with_oopz(state, |api, cache, _| async move {
        let data = api.subscribed_areas().await?;
        Ok((data, cache))
    })
    .await?;
    let parsed = parse_subscribed_areas(&data)?;
    cache.set_subscriptions(super::folders::parse_raw_subscriptions(&data));
    if let Some(arr) = parsed.as_array() {
        let ids: Vec<String> = arr
            .iter()
            .filter_map(|v| {
                v.get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            })
            .collect();
        cache.set_areas(ids);
    }
    Ok(parsed)
}

pub(super) fn guild_folders(state: &Mutex<AppState>) -> AppResult<Value> {
    lock(state)?.oopz.as_ref().ok_or(AppError::NotLoggedIn)?;
    Ok(Value::Array(Vec::new()))
}

pub(super) async fn channels(state: &Mutex<AppState>, guild_id: &str) -> AppResult<Vec<Channel>> {
    let area_id = guild_id.to_owned();
    let (api, cache, raw_channels) = with_oopz(state, move |api, cache, _| async move {
        let data = api.area_channels(&area_id).await?;
        Ok((api, cache, data))
    })
    .await?;

    let (mut channels, voice_ids) = parse_area_channels(&raw_channels)?;
    if voice_ids.is_empty() {
        cache.record_channels(guild_id, &channels);
        return Ok(channels);
    }

    let members_data = match api.voice_members_by_channels(guild_id, &voice_ids).await {
        Ok(data) => data,
        Err(e) => {
            log::warn!("获取 OOPZ 语音频道成员失败：{e}");
            cache.record_channels(guild_id, &channels);
            return Ok(channels);
        }
    };

    let mut uids = Vec::new();
    let mut seen = HashSet::new();
    if let Some(map) = members_data
        .get("channelMembers")
        .and_then(Value::as_object)
    {
        for rows in map.values().filter_map(Value::as_array) {
            for row in rows {
                let uid = str_field(row, "uid");
                if !uid.is_empty() && seen.insert(uid.clone()) {
                    uids.push(uid);
                }
            }
        }
    }
    if !uids.is_empty() {
        let (persons_res, nicks_res) = tokio::join!(
            api.person_infos(&uids),
            api.user_area_nicknames(guild_id, &uids)
        );
        let persons = build_person_map(match persons_res {
            Ok(v) => Some(v),
            Err(e) => {
                log::warn!("获取 OOPZ 成员资料失败：{e}");
                None
            }
        });
        let nicknames = build_nickname_map(match nicks_res {
            Ok(v) => Some(v),
            Err(e) => {
                log::warn!("获取 OOPZ 成员域昵称失败：{e}");
                None
            }
        });
        cache_person_map(&cache, &persons, &nicknames);
        attach_voice_users(&mut channels, &members_data, &persons, &nicknames);
    }
    cache.record_channels(guild_id, &channels);
    Ok(channels)
}

pub(super) async fn channel_guild(state: &Mutex<AppState>, channel_id: &str) -> AppResult<String> {
    let cache = {
        let s = lock(state)?;
        s.oopz.as_ref().ok_or(AppError::NotLoggedIn)?;
        s.oopz_cache.clone()
    };
    if let Some(area) = cache.area_of_channel(channel_id) {
        return Ok(area);
    }
    let mut areas = cache.areas();
    if areas.is_empty() {
        let _ = guilds(state).await?;
        areas = cache.areas();
    }
    for area in areas {
        let _ = channels(state, &area).await?;
        if let Some(found) = cache.area_of_channel(channel_id) {
            return Ok(found);
        }
    }
    Err(AppError::Other("未找到所属域".into()))
}

pub(super) async fn guild_access(
    state: &Mutex<AppState>,
    guild_id: &str,
) -> AppResult<GuildAccess> {
    let area_id = guild_id.to_owned();
    let data = with_oopz_api(
        state,
        move |api| async move { api.area_info(&area_id).await },
    )
    .await?;
    parse_area_access(guild_id, &data)
}

pub(super) async fn members(
    state: &Mutex<AppState>,
    guild_id: &str,
    page: u32,
) -> AppResult<MemberPage> {
    let p = page.max(1);
    let offset_start = u64::from(p - 1) * 50;
    let offset_end = offset_start + 49;
    let area_id = guild_id.to_owned();
    let (api, cache, data) = with_oopz(state, move |api, cache, _| async move {
        let data = api.area_members(&area_id, offset_start, offset_end).await?;
        Ok((api, cache, data))
    })
    .await?;
    let rows = data
        .get("members")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let uids: Vec<String> = rows
        .iter()
        .filter_map(|r| {
            let u = str_field(r, "uid");
            (!u.is_empty()).then_some(u)
        })
        .collect();
    let (persons, nicks) = if uids.is_empty() {
        (HashMap::new(), HashMap::new())
    } else {
        let (p_res, n_res) = tokio::join!(
            api.person_infos(&uids),
            api.user_area_nicknames(guild_id, &uids)
        );
        let persons = build_person_map(p_res.ok());
        let nicks = build_nickname_map(n_res.ok());
        cache_person_map(&cache, &persons, &nicks);
        (persons, nicks)
    };
    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let uid = str_field(row, "uid");
        if uid.is_empty() {
            continue;
        }
        let person = persons.get(&uid);
        let nickname = nicks.get(&uid).cloned().unwrap_or_default();
        let role_id = int_field(row, "role").unwrap_or(-1);
        let roles = if role_id > 0 {
            vec![role_id]
        } else {
            Vec::new()
        };
        let pid_val = person.map(|x| x.pid.clone()).unwrap_or_default();
        let cid_val = person.map(|x| x.common_id.clone()).unwrap_or_default();
        let online = int_field(row, "online").unwrap_or(0) != 0;
        let activity = online.then(|| oopz_member_activity(row)).flatten();
        items.push(Member {
            id: uid,
            username: person.map(|x| x.name.clone()).unwrap_or_default(),
            nickname,
            identify_num: if pid_val.is_empty() {
                cid_val.clone()
            } else {
                pid_val.clone()
            },
            avatar: person.map(|x| x.avatar.clone()).unwrap_or_default(),
            online,
            bot: false,
            roles,
            color: 0,
            pid: pid_val,
            common_id: cid_val,
            activity,
        });
    }
    let total = int_field(&data, "totalCount")
        .and_then(|n| u64::try_from(n).ok())
        .unwrap_or_else(|| u64::try_from(items.len()).unwrap_or(0));
    let online = u64::try_from(items.iter().filter(|m| m.online).count()).unwrap_or(0);
    let offline = total.saturating_sub(online);
    let page_total = u32::try_from(total.div_ceil(50)).unwrap_or(u32::MAX).max(1);
    Ok(MemberPage {
        items,
        page: p,
        page_total,
        total,
        online,
        offline,
    })
}

pub(super) fn oopz_member_activity(row: &Value) -> Option<MemberActivity> {
    let name = str_field(row, "playingState");
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let kind = match str_field(row, "displayType")
        .trim()
        .to_ascii_uppercase()
        .as_str()
    {
        "GAME" => ActivityKind::Game,
        "MUSIC" => ActivityKind::Music,
        "TALK_ROOM" => ActivityKind::TalkRoom,
        _ => return None,
    };
    Some(MemberActivity {
        kind,
        name: name.to_owned(),
        detail: String::new(),
    })
}

pub(super) fn subscribe_members(state: &Mutex<AppState>) -> AppResult<()> {
    lock(state)?.oopz.as_ref().ok_or(AppError::NotLoggedIn)?;
    Ok(())
}

pub(super) async fn activate_guild(state: &Mutex<AppState>, guild_id: &str) -> AppResult<Value> {
    let area_id = guild_id.to_owned();
    let (data, cache) = with_oopz(state, move |api, cache, _| async move {
        let data = api.enter_area(&area_id).await?;
        Ok((data, cache))
    })
    .await?;
    let mut areas = cache.areas();
    if !areas.iter().any(|a| a == guild_id) {
        areas.push(guild_id.to_owned());
        cache.set_areas(areas);
    }
    Ok(data)
}

pub(super) fn emojis(state: &Mutex<AppState>) -> AppResult<EmojiSet> {
    lock(state)?.oopz.as_ref().ok_or(AppError::NotLoggedIn)?;
    Ok(EmojiSet::default())
}

pub(super) async fn unread(
    state: &Mutex<AppState>,
    guild_ids: Option<&[String]>,
) -> AppResult<Vec<ChannelUnread>> {
    let (api, cache, cred) = oopz_api_and_cache(state)?;
    let areas = if let Some(ids) = guild_ids.filter(|g| !g.is_empty()) {
        ids.to_vec()
    } else {
        let cached = cache.areas();
        if cached.is_empty() {
            let _ = guilds(state).await?;
            cache.areas()
        } else {
            cached
        }
    };
    if areas.is_empty() {
        return Ok(Vec::new());
    }
    let (unread_res, mention_res) =
        tokio::join!(api.areas_unread(&areas), api.areas_mention_unread(&areas));
    if matches!(unread_res, Err(AppError::Unauthorized(_)))
        || matches!(mention_res, Err(AppError::Unauthorized(_)))
    {
        expire_oopz(state, &cred.uid, &cred.signature);
    }
    let unread_val = unread_res?;
    let mention_val = mention_res.unwrap_or(Value::Null);
    let mut mention_counts: HashMap<String, (u32, i64)> = HashMap::new();
    if let Some(map) = mention_val.get("mentionUnReads").and_then(Value::as_object) {
        for rows in map.values().filter_map(Value::as_array) {
            for r in rows {
                let cid = str_field(r, "channel");
                if cid.is_empty() {
                    continue;
                }
                let count = int_field(r, "count")
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(0);
                let read_at = timestamp_to_ms(&str_field(r, "hasReadTime"));
                mention_counts.insert(cid, (count, read_at));
            }
        }
    }
    let mut out = Vec::new();
    if let Some(map) = unread_val.get("unReads").and_then(Value::as_object) {
        for (area, rows_val) in map {
            let Some(rows) = rows_val.as_array() else {
                continue;
            };
            for r in rows {
                let cid = str_field(r, "channel");
                if cid.is_empty() {
                    continue;
                }
                let count = int_field(r, "count").unwrap_or(0);
                let (mentions, read_at) = mention_counts.get(&cid).copied().unwrap_or((0, 0));
                out.push(ChannelUnread {
                    guild_id: area.clone(),
                    channel_id: cid,
                    unread: count > 0,
                    mentions,
                    read_at,
                });
            }
        }
    }
    Ok(out)
}
