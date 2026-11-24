use std::sync::Mutex;

use tauri::State;

use super::{AppState, resolve_platform_for_channel, resolve_platform_for_guild};
use crate::error::AppResult;
pub use crate::platform::GuildMutes;
use crate::platform::{MuteKind, Platform};

#[tauri::command]
pub async fn guild_mute(
    guild_id: String,
    user_id: String,
    kind: String,
    on: bool,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let kind = MuteKind::parse(&kind)?;
    resolve_platform_for_guild(&state, &guild_id, platform)?
        .backend()
        .guild_mute(&state, &guild_id, &user_id, kind, on)
        .await
}

#[tauri::command]
pub async fn guild_mutes(
    guild_id: String,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<GuildMutes> {
    resolve_platform_for_guild(&state, &guild_id, platform)?
        .backend()
        .guild_mutes(&state, &guild_id)
        .await
}

#[tauri::command]
pub async fn voice_kick(
    channel_id: String,
    user_id: String,
    guild_id: Option<String>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let p = match (platform, guild_id.as_deref()) {
        (Some(p), _) => p,
        (None, Some(g)) if !g.is_empty() => resolve_platform_for_guild(&state, g, None)?,
        (None, _) => resolve_platform_for_channel(&state, &channel_id, None)?,
    };
    p.backend()
        .voice_kick(&state, &channel_id, &user_id, guild_id.as_deref())
        .await
}

#[tauri::command]
pub async fn voice_move(
    channel_id: String,
    user_id: String,
    from_channel_id: Option<String>,
    guild_id: Option<String>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let p = match (platform, guild_id.as_deref()) {
        (Some(p), _) => p,
        (None, Some(g)) if !g.is_empty() => resolve_platform_for_guild(&state, g, None)?,
        (None, _) => resolve_platform_for_channel(&state, &channel_id, None)?,
    };
    p.backend()
        .voice_move(
            &state,
            &channel_id,
            &user_id,
            from_channel_id.as_deref(),
            guild_id.as_deref(),
        )
        .await
}

#[tauri::command]
pub async fn guild_kick(
    guild_id: String,
    user_id: String,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    resolve_platform_for_guild(&state, &guild_id, platform)?
        .backend()
        .guild_kick(&state, &guild_id, &user_id)
        .await
}

#[tauri::command]
pub async fn guild_ban(
    guild_id: String,
    user_id: String,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    resolve_platform_for_guild(&state, &guild_id, platform)?
        .backend()
        .guild_ban(&state, &guild_id, &user_id)
        .await
}
