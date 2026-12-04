#[cfg(windows)]
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use super::super::{AccountGuard, ChannelKind, GuildMutes, MuteKind, PreparedVoice};
#[cfg(windows)]
use super::super::{PreparedShare, PreparedWatch};
use super::guild::{channels, resolve_area_id};
use super::parse::{int_field, str_field};
use super::{OopzAccountGuard, OopzVoiceStarter};
use crate::commands::{AppState, expire_oopz, lock, oopz_api_and_cache, with_oopz, with_oopz_api};
use crate::error::{AppError, AppResult};
use crate::oopz::api::{OopzApi, OopzProfile};
use crate::oopz::auth::OopzCredential;
use crate::oopz::cache::{CachedPerson, OopzCache};
#[cfg(windows)]
use crate::oopz::share::OopzShareSignaling;
use crate::oopz::voice::OopzVoiceContext;
#[cfg(windows)]
use crate::share::signaling::Vendor;

fn now_millis() -> i64 {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    i64::try_from(millis).unwrap_or(i64::MAX)
}

pub(super) async fn oopz_self_detail(
    state: &Mutex<AppState>,
    api: &OopzApi,
    cred: &OopzCredential,
) -> AppResult<OopzProfile> {
    let profile = api.self_detail(&cred.uid).await;
    if matches!(profile, Err(AppError::Unauthorized(_))) {
        expire_oopz(state, &cred.uid, &cred.signature);
    }
    profile
}

pub(super) fn golive_allowed(state: &Mutex<AppState>) -> AppResult<bool> {
    lock(state)?.oopz.as_ref().ok_or(AppError::NotLoggedIn)?;
    Ok(true)
}

fn remember_self_profile(cache: &OopzCache, profile: &OopzProfile) {
    cache.remember_person(CachedPerson {
        uid: profile.uid.clone(),
        pid: profile.pid.clone(),
        common_id: profile.pid.clone(),
        name: profile.name.clone(),
        avatar: profile.avatar.clone(),
        bot: false,
        system: false,
    });
}

pub(super) async fn prepare_voice_join(
    state: &Mutex<AppState>,
    channel_id: &str,
) -> AppResult<PreparedVoice> {
    let area_id = resolve_area_id(state, channel_id, None).await?;
    let (api, cache, cred) = oopz_api_and_cache(state)?;
    let signature = cred.signature.clone();
    let profile = oopz_self_detail(state, &api, &cred).await?;
    remember_self_profile(&cache, &profile);
    Ok(Box::new(OopzVoiceStarter {
        ctx: OopzVoiceContext {
            api,
            cache,
            area_id,
            channel_id: channel_id.to_owned(),
            self_uid: profile.uid,
            self_pid: profile.pid,
            self_name: profile.name,
            self_avatar: profile.avatar,
        },
        signature,
    }))
}

pub(super) fn capture_account_guard(state: &Mutex<AppState>) -> AppResult<AccountGuard> {
    let s = lock(state)?;
    let cred = &s.oopz.as_ref().ok_or(AppError::NotLoggedIn)?.cred;
    Ok(Box::new(OopzAccountGuard {
        uid: cred.uid.clone(),
        signature: cred.signature.clone(),
    }))
}

#[cfg(windows)]
pub(super) async fn prepare_share(
    state: &Mutex<AppState>,
    channel_id: &str,
) -> AppResult<PreparedShare> {
    let area_id = resolve_area_id(state, channel_id, None).await?;
    let (api, cache, cred) = oopz_api_and_cache(state)?;
    let profile = oopz_self_detail(state, &api, &cred).await?;
    remember_self_profile(&cache, &profile);
    let signaling = OopzShareSignaling::new(api, cache, area_id, profile.pid);
    Ok(PreparedShare {
        user_id: cred.uid,
        vendor: Vendor::Agora,
        signaling: Arc::new(signaling),
    })
}

#[cfg(windows)]
pub(super) async fn prepare_watch(
    state: &Mutex<AppState>,
    channel_id: &str,
) -> AppResult<PreparedWatch> {
    let area_id = resolve_area_id(state, channel_id, None).await?;
    let (api, cache, cred) = oopz_api_and_cache(state)?;
    let profile = oopz_self_detail(state, &api, &cred).await?;
    remember_self_profile(&cache, &profile);
    let signaling = OopzShareSignaling::new(api, cache, area_id, profile.pid);
    Ok(PreparedWatch {
        user_id: cred.uid,
        vendor: Some(Vendor::Agora),
        signaling: Arc::new(signaling),
    })
}

pub(super) async fn guild_mute(
    state: &Mutex<AppState>,
    guild_id: &str,
    user_id: &str,
    kind: MuteKind,
    on: bool,
) -> AppResult<()> {
    if kind == MuteKind::Deafen {
        return Err(AppError::Other("OOPZ 暂不支持服务端关闭听筒".into()));
    }
    let area = guild_id.to_owned();
    let target = user_id.to_owned();
    with_oopz(state, move |api, _, _| async move {
        if !on {
            api.recover_voice(&area, &target).await?;
            return Ok(());
        }
        let choices = api.disable_voice_selector().await?;
        let interval_id = choices
            .as_array()
            .and_then(|arr| {
                arr.iter()
                    .find(|c| int_field(c, "seconds") == Some(60))
                    .or_else(|| arr.first())
            })
            .map(|c| str_field(c, "id"))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::Format("禁麦时长选项为空".into()))?;
        api.disable_voice(&area, &target, &interval_id).await?;
        Ok(())
    })
    .await
}

pub(super) async fn guild_mutes(state: &Mutex<AppState>, guild_id: &str) -> AppResult<GuildMutes> {
    let area = guild_id.to_owned();
    with_oopz(state, move |api, _, cred| async move {
        let info = api.area_info(&area).await?;
        let until = int_field(&info, "disableVoiceTo").unwrap_or(0);
        let mute = if until > now_millis() {
            vec![cred.uid]
        } else {
            Vec::new()
        };
        Ok(GuildMutes {
            mute,
            deafen: Vec::new(),
        })
    })
    .await
}

pub(super) async fn voice_kick(
    state: &Mutex<AppState>,
    channel_id: &str,
    user_id: &str,
    guild_id: Option<&str>,
) -> AppResult<()> {
    let area_id = resolve_area_id(state, channel_id, guild_id).await?;
    let cid = channel_id.to_owned();
    let uid = user_id.to_owned();
    with_oopz_api(state, move |api| async move {
        api.remove_from_channel(&area_id, &cid, &uid).await?;
        Ok(())
    })
    .await
}

pub(super) async fn voice_move(
    state: &Mutex<AppState>,
    channel_id: &str,
    user_id: &str,
    from_channel_id: Option<&str>,
    guild_id: Option<&str>,
) -> AppResult<()> {
    let area_id = resolve_area_id(state, channel_id, guild_id).await?;
    let mut from_channel = from_channel_id
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            lock(state)
                .ok()
                .and_then(|s| s.oopz_cache.voice_location(user_id))
                .map(|(_, cid)| cid)
        });
    if from_channel.is_none() {
        let list = channels(state, &area_id).await?;
        from_channel = list
            .into_iter()
            .find(|c| c.kind == ChannelKind::Voice && c.users.iter().any(|u| u.id == user_id))
            .map(|c| c.id);
    }
    let from = from_channel.ok_or_else(|| AppError::Other("未找到成员当前所在语音频道".into()))?;
    let to = channel_id.to_owned();
    let target = user_id.to_owned();
    with_oopz_api(state, move |api| async move {
        api.drag_into(&area_id, &from, &to, &target).await?;
        Ok(())
    })
    .await
}
