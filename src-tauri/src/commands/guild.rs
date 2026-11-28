use std::sync::Mutex;

use serde_json::Value;
use tauri::State;

use super::{
    AppState, resolve_platform, resolve_platform_for_channel, resolve_platform_for_guild,
    resolve_platform_for_user,
};
use crate::error::AppResult;
use crate::platform::{
    Channel, EmojiSet, GuildAccess, GuildFolderEntry, MemberPage, Platform, UserProfile,
};

#[tauri::command]
pub async fn me(platform: Option<Platform>, state: State<'_, Mutex<AppState>>) -> AppResult<Value> {
    resolve_platform(&state, platform)?
        .backend()
        .me(&state)
        .await
}

#[tauri::command]
pub async fn guilds(
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<Value> {
    resolve_platform(&state, platform)?
        .backend()
        .guilds(&state)
        .await
}

#[tauri::command]
pub async fn guild_folders(
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<Value> {
    resolve_platform(&state, platform)?
        .backend()
        .guild_folders(&state)
        .await
}

#[tauri::command]
pub async fn sort_guilds(
    folders: Vec<GuildFolderEntry>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<Vec<GuildFolderEntry>> {
    resolve_platform(&state, platform)?
        .backend()
        .sort_guilds(&state, folders)
        .await
}

#[tauri::command]
pub async fn update_guild_folder(
    folder_id: String,
    name: String,
    color: Option<u32>,
    folders: Vec<GuildFolderEntry>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<Vec<GuildFolderEntry>> {
    resolve_platform(&state, platform)?
        .backend()
        .update_guild_folder(&state, &folder_id, &name, color, folders)
        .await
}

#[tauri::command]
pub async fn channels(
    guild_id: String,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<Vec<Channel>> {
    resolve_platform_for_guild(&state, &guild_id, platform)?
        .backend()
        .channels(&state, &guild_id)
        .await
}

#[tauri::command]
pub async fn channel_guild(
    channel_id: String,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<String> {
    resolve_platform_for_channel(&state, &channel_id, platform)?
        .backend()
        .channel_guild(&state, &channel_id)
        .await
}

#[tauri::command]
pub async fn guild_access(
    guild_id: String,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<GuildAccess> {
    resolve_platform_for_guild(&state, &guild_id, platform)?
        .backend()
        .guild_access(&state, &guild_id)
        .await
}

#[tauri::command]
pub async fn members(
    guild_id: String,
    channel_id: Option<String>,
    page: u32,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<MemberPage> {
    resolve_platform_for_guild(&state, &guild_id, platform)?
        .backend()
        .members(&state, &guild_id, channel_id.as_deref(), page)
        .await
}

#[tauri::command]
pub async fn user_profile(
    user_id: String,
    guild_id: Option<String>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<UserProfile> {
    let uid = user_id.trim();
    let gid = guild_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
    resolve_platform_for_user(&state, uid, gid, platform)?
        .backend()
        .user_profile(&state, uid, gid)
        .await
}

#[tauri::command]
pub async fn subscribe_members(
    channel_id: String,
    start: i64,
    end: i64,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    resolve_platform_for_channel(&state, &channel_id, platform)?
        .backend()
        .subscribe_members(&state, &channel_id, start, end)
        .await
}

#[tauri::command]
pub async fn activate_guild(
    guild_id: String,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<Value> {
    resolve_platform_for_guild(&state, &guild_id, platform)?
        .backend()
        .activate_guild(&state, &guild_id)
        .await
}

#[tauri::command]
pub async fn emojis(
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<EmojiSet> {
    resolve_platform(&state, platform)?
        .backend()
        .emojis(&state)
        .await
}
