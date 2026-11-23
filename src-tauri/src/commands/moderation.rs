use std::sync::Mutex;

use tauri::State;

use super::AppState;
use crate::error::AppResult;
pub use crate::platform::GuildMutes;
use crate::platform::{MuteKind, Platform};

#[tauri::command]
pub async fn guild_mute(
    guild_id: String,
    user_id: String,
    kind: String,
    on: bool,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let kind = MuteKind::parse(&kind)?;
    Platform::default()
        .backend()
        .guild_mute(&state, &guild_id, &user_id, kind, on)
        .await
}

#[tauri::command]
pub async fn guild_mutes(
    guild_id: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<GuildMutes> {
    Platform::default()
        .backend()
        .guild_mutes(&state, &guild_id)
        .await
}

#[tauri::command]
pub async fn voice_kick(
    channel_id: String,
    user_id: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    Platform::default()
        .backend()
        .voice_kick(&state, &channel_id, &user_id)
        .await
}

#[tauri::command]
pub async fn voice_move(
    channel_id: String,
    user_id: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    Platform::default()
        .backend()
        .voice_move(&state, &channel_id, &user_id)
        .await
}

#[tauri::command]
pub async fn guild_kick(
    guild_id: String,
    user_id: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    Platform::default()
        .backend()
        .guild_kick(&state, &guild_id, &user_id)
        .await
}

#[tauri::command]
pub async fn guild_ban(
    guild_id: String,
    user_id: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    Platform::default()
        .backend()
        .guild_ban(&state, &guild_id, &user_id)
        .await
}
