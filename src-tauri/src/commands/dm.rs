use std::sync::Mutex;

use serde_json::Value;
use tauri::State;

use super::{AppState, resolve_platform, resolve_platform_for_dm};
use crate::error::AppResult;
use crate::platform::{DmChat, DmPage, DmSent, History, MessageContext, Platform};

#[tauri::command]
pub async fn conversations(
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<Value> {
    resolve_platform(&state, platform)?
        .backend()
        .conversations(&state)
        .await
}

#[tauri::command]
pub async fn dm_chats(
    page: u32,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<DmPage> {
    resolve_platform(&state, platform)?
        .backend()
        .dm_chats(&state, page)
        .await
}

#[tauri::command]
pub async fn open_dm(
    user_id: String,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<DmChat> {
    resolve_platform_for_dm(&state, None, None, Some(&user_id), platform)?
        .backend()
        .open_dm(&state, &user_id)
        .await
}

#[tauri::command]
pub async fn dm_messages(
    chat_code: String,
    before: Option<String>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<History> {
    resolve_platform_for_dm(&state, Some(&chat_code), None, None, platform)?
        .backend()
        .dm_messages(&state, &chat_code, before.as_deref())
        .await
}

#[tauri::command]
pub async fn mark_dm_read(
    chat_code: String,
    msg_id: String,
    time: i64,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    resolve_platform_for_dm(&state, Some(&chat_code), Some(&msg_id), None, platform)?
        .backend()
        .mark_dm_read(&state, &chat_code, &msg_id, time)
        .await
}

#[tauri::command]
pub async fn send_direct(
    user_id: String,
    kind: u8,
    content: String,
    quote: Option<String>,
    chat_code: Option<String>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<DmSent> {
    resolve_platform_for_dm(&state, chat_code.as_deref(), None, Some(&user_id), platform)?
        .backend()
        .send_direct(
            &state,
            &user_id,
            kind,
            &content,
            quote.as_deref(),
            chat_code.as_deref(),
        )
        .await
}

#[tauri::command]
pub async fn update_dm_message(
    msg_id: String,
    content: String,
    channel_id: Option<String>,
    target_id: Option<String>,
    raw_timestamp: Option<String>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let ctx = MessageContext {
        channel_id,
        raw_timestamp,
        target_id,
        ..MessageContext::default()
    };
    resolve_platform_for_dm(
        &state,
        ctx.channel_id.as_deref(),
        Some(&msg_id),
        ctx.target_id.as_deref(),
        platform,
    )?
    .backend()
    .update_dm_message(&state, &msg_id, &content, &ctx)
    .await
}

#[tauri::command]
pub async fn delete_dm_message(
    msg_id: String,
    channel_id: Option<String>,
    target_id: Option<String>,
    raw_timestamp: Option<String>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let ctx = MessageContext {
        channel_id,
        raw_timestamp,
        target_id,
        ..MessageContext::default()
    };
    resolve_platform_for_dm(
        &state,
        ctx.channel_id.as_deref(),
        Some(&msg_id),
        ctx.target_id.as_deref(),
        platform,
    )?
    .backend()
    .delete_dm_message(&state, &msg_id, &ctx)
    .await
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn dm_reaction(
    msg_id: String,
    emoji: String,
    add: bool,
    channel_id: Option<String>,
    target_id: Option<String>,
    anchor_id: Option<String>,
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let ctx = MessageContext {
        channel_id,
        target_id,
        anchor_id,
        ..MessageContext::default()
    };
    resolve_platform_for_dm(
        &state,
        ctx.channel_id.as_deref(),
        Some(&msg_id),
        ctx.target_id.as_deref(),
        platform,
    )?
    .backend()
    .dm_reaction(&state, &msg_id, &emoji, add, &ctx)
    .await
}
