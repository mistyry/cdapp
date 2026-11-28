use std::sync::Mutex;

use crate::error::{AppError, AppResult};
use crate::platform::{MessageContext, Platform};

use super::{AppState, lock};

fn select_logged_in(
    s: &AppState,
    explicit: Option<Platform>,
    hint: Option<Platform>,
) -> AppResult<Platform> {
    if let Some(p) = explicit {
        return Ok(p);
    }
    match (s.token.is_some(), s.oopz.is_some()) {
        (true, false) => Ok(Platform::Kook),
        (false, true) => Ok(Platform::Oopz),
        (false, false) => Err(AppError::NotLoggedIn),
        (true, true) => Ok(hint.or(s.active_platform).unwrap_or(Platform::Kook)),
    }
}

pub(crate) fn resolve_platform(
    state: &Mutex<AppState>,
    explicit: Option<Platform>,
) -> AppResult<Platform> {
    let s = lock(state)?;
    select_logged_in(&s, explicit, None)
}

pub(crate) fn resolve_platform_for_guild(
    state: &Mutex<AppState>,
    guild_id: &str,
    explicit: Option<Platform>,
) -> AppResult<Platform> {
    let s = lock(state)?;
    let is_oopz_guild = !guild_id.is_empty()
        && (s.oopz_cache.areas().iter().any(|a| a == guild_id)
            || (guild_id.bytes().all(|b| b.is_ascii_alphanumeric())
                && !guild_id.bytes().all(|b| b.is_ascii_digit())));
    let hint = is_oopz_guild.then_some(Platform::Oopz);
    select_logged_in(&s, explicit, hint)
}

pub(crate) fn resolve_platform_for_channel(
    state: &Mutex<AppState>,
    channel_id: &str,
    explicit: Option<Platform>,
) -> AppResult<Platform> {
    let s = lock(state)?;
    let hint = if !channel_id.is_empty() && s.oopz_cache.area_of_channel(channel_id).is_some() {
        Some(Platform::Oopz)
    } else if !channel_id.is_empty() && s.gate.guild_of(channel_id).is_some() {
        Some(Platform::Kook)
    } else if !channel_id.is_empty()
        && channel_id.bytes().all(|b| b.is_ascii_alphanumeric())
        && !channel_id.bytes().all(|b| b.is_ascii_digit())
    {
        Some(Platform::Oopz)
    } else {
        None
    };
    select_logged_in(&s, explicit, hint)
}

pub(crate) fn resolve_platform_for_message(
    state: &Mutex<AppState>,
    msg_id: &str,
    ctx: &MessageContext,
    explicit: Option<Platform>,
) -> AppResult<Platform> {
    let s = lock(state)?;
    let hint = if s.oopz_cache.message_meta(msg_id).is_some()
        || ctx.raw_timestamp.is_some()
        || ctx
            .channel_id
            .as_deref()
            .is_some_and(|c| s.oopz_cache.area_of_channel(c).is_some())
        || ctx
            .guild_id
            .as_deref()
            .is_some_and(|g| s.oopz_cache.areas().iter().any(|a| a == g))
    {
        Some(Platform::Oopz)
    } else {
        None
    };
    select_logged_in(&s, explicit, hint)
}

pub(crate) fn resolve_platform_for_dm(
    state: &Mutex<AppState>,
    chat_code: Option<&str>,
    msg_id: Option<&str>,
    user_id: Option<&str>,
    explicit: Option<Platform>,
) -> AppResult<Platform> {
    let s = lock(state)?;
    let hint = if chat_code.is_some_and(|c| s.oopz_cache.owns_dm(c))
        || msg_id.is_some_and(|m| s.oopz_cache.message_meta(m).is_some_and(|x| x.is_dm))
        || user_id.is_some_and(|u| s.oopz_cache.person(u).is_some())
        || chat_code.is_some_and(|c| {
            c.bytes().all(|b| b.is_ascii_alphanumeric()) && !c.bytes().all(|b| b.is_ascii_digit())
        }) {
        Some(Platform::Oopz)
    } else {
        None
    };
    select_logged_in(&s, explicit, hint)
}

pub(crate) fn resolve_platform_for_user(
    state: &Mutex<AppState>,
    user_id: &str,
    guild_id: Option<&str>,
    explicit: Option<Platform>,
) -> AppResult<Platform> {
    let s = lock(state)?;
    let user_id = user_id.trim();
    let guild_id = guild_id.map(str::trim).filter(|g| !g.is_empty());
    let is_alnum_non_digit = |id: &str| {
        !id.is_empty()
            && id.bytes().all(|b| b.is_ascii_alphanumeric())
            && !id.bytes().all(|b| b.is_ascii_digit())
    };
    let hint = if let Some(gid) = guild_id {
        if s.oopz_cache.areas().iter().any(|a| a == gid) || is_alnum_non_digit(gid) {
            Some(Platform::Oopz)
        } else if gid.bytes().all(|b| b.is_ascii_digit()) {
            Some(Platform::Kook)
        } else {
            None
        }
    } else if !user_id.is_empty()
        && (s.oopz_cache.person(user_id).is_some() || is_alnum_non_digit(user_id))
    {
        Some(Platform::Oopz)
    } else if !user_id.is_empty() && user_id.bytes().all(|b| b.is_ascii_digit()) {
        Some(Platform::Kook)
    } else {
        None
    };
    select_logged_in(&s, explicit, hint)
}
