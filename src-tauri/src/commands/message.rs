use std::sync::Mutex;

use serde_json::Value;
use tauri::State;

use super::{
    AppState, lock, resolve_platform, resolve_platform_for_channel, resolve_platform_for_guild,
    resolve_platform_for_message,
};
use crate::error::{AppError, AppResult};
use crate::platform::{ChannelUnread, History, MessageContext, MessageLocation, Platform};

fn route_channel(
    state: &Mutex<AppState>,
    channel_id: &str,
    guild_id: Option<&str>,
    platform: Option<Platform>,
) -> AppResult<Platform> {
    if let Some(p) = platform {
        return Ok(p);
    }
    if let Some(g) = guild_id.filter(|s| !s.is_empty()) {
        let s = lock(state)?;
        let known = s.oopz_cache.area_of_channel(channel_id).is_some()
            || s.gate.guild_of(channel_id).is_some();
        drop(s);
        if !known {
            return resolve_platform_for_guild(state, g, None);
        }
    }
    resolve_platform_for_channel(state, channel_id, None)
}

#[tauri::command]
pub async fn messages(
    channel_id: String,
    before: Option<String>,
    guild_id: Option<String>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<History> {
    route_channel(&state, &channel_id, guild_id.as_deref(), platform)?
        .backend()
        .messages(&state, &channel_id, before.as_deref(), guild_id.as_deref())
        .await
}

#[tauri::command]
pub async fn messages_after(
    channel_id: String,
    after: String,
    guild_id: Option<String>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<History> {
    route_channel(&state, &channel_id, guild_id.as_deref(), platform)?
        .backend()
        .messages_after(&state, &channel_id, &after, guild_id.as_deref())
        .await
}

#[tauri::command]
pub async fn locate_message(
    msg_id: String,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<Option<MessageLocation>> {
    resolve_platform(&state, platform)?
        .backend()
        .locate_message(&state, &msg_id)
        .await
}

#[tauri::command]
pub async fn send_message(
    channel_id: String,
    kind: u8,
    content: String,
    quote: Option<String>,
    guild_id: Option<String>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<Value> {
    route_channel(&state, &channel_id, guild_id.as_deref(), platform)?
        .backend()
        .send_message(
            &state,
            &channel_id,
            kind,
            &content,
            quote.as_deref(),
            guild_id.as_deref(),
        )
        .await
}

#[tauri::command]
pub async fn update_message(
    msg_id: String,
    content: String,
    guild_id: Option<String>,
    channel_id: Option<String>,
    raw_timestamp: Option<String>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let ctx = MessageContext {
        guild_id,
        channel_id,
        raw_timestamp,
        ..MessageContext::default()
    };
    resolve_platform_for_message(&state, &msg_id, &ctx, platform)?
        .backend()
        .update_message(&state, &msg_id, &content, &ctx)
        .await
}

#[tauri::command]
pub async fn delete_message(
    msg_id: String,
    guild_id: Option<String>,
    channel_id: Option<String>,
    raw_timestamp: Option<String>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let ctx = MessageContext {
        guild_id,
        channel_id,
        raw_timestamp,
        ..MessageContext::default()
    };
    resolve_platform_for_message(&state, &msg_id, &ctx, platform)?
        .backend()
        .delete_message(&state, &msg_id, &ctx)
        .await
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn reaction(
    msg_id: String,
    emoji: String,
    add: bool,
    guild_id: Option<String>,
    channel_id: Option<String>,
    anchor_id: Option<String>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let ctx = MessageContext {
        guild_id,
        channel_id,
        anchor_id,
        ..MessageContext::default()
    };
    resolve_platform_for_message(&state, &msg_id, &ctx, platform)?
        .backend()
        .reaction(&state, &msg_id, &emoji, add, &ctx)
        .await
}

#[tauri::command]
pub async fn mark_read(
    channel_id: String,
    msg_id: String,
    time: i64,
    guild_id: Option<String>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<Value> {
    route_channel(&state, &channel_id, guild_id.as_deref(), platform)?
        .backend()
        .mark_read(&state, &channel_id, &msg_id, time, guild_id.as_deref())
        .await
}

#[tauri::command]
pub async fn unread(
    guild_ids: Option<Vec<String>>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<Vec<ChannelUnread>> {
    if let Some(p) = platform {
        return p.backend().unread(&state, guild_ids.as_deref()).await;
    }
    if let Some(ids) = guild_ids.as_deref().filter(|g| !g.is_empty()) {
        return resolve_platform_for_guild(&state, &ids[0], None)?
            .backend()
            .unread(&state, Some(ids))
            .await;
    }
    let (has_kook, has_oopz) = {
        let s = lock(&state)?;
        (s.token.is_some(), s.oopz.is_some())
    };
    if !has_kook && !has_oopz {
        return Err(AppError::NotLoggedIn);
    }
    let mut out = Vec::new();
    if has_kook {
        out.extend(Platform::Kook.backend().unread(&state, None).await?);
    }
    if has_oopz {
        out.extend(Platform::Oopz.backend().unread(&state, None).await?);
    }
    Ok(out)
}
