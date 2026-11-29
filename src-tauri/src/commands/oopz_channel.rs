use std::sync::Mutex;

use tauri::State;

use super::{AppState, with_oopz};
use crate::error::AppResult;
use crate::oopz::api::{
    OopzChannelCreateReq, OopzChannelDragGroup, OopzChannelSetting, OopzChannelSettingEdit,
    OopzMemberItem,
};

#[tauri::command]
pub async fn oopz_group_create(
    area: String,
    name: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<String> {
    with_oopz(&state, move |api, _, _| async move {
        api.create_group(&area, &name).await
    })
    .await
}

#[tauri::command]
pub async fn oopz_group_rename(
    area: String,
    group_id: String,
    name: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    with_oopz(&state, move |api, _, _| async move {
        api.rename_group(&area, &group_id, &name).await
    })
    .await
}

#[tauri::command]
pub async fn oopz_group_delete(
    area: String,
    group_id: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    with_oopz(&state, move |api, _, _| async move {
        api.delete_group(&area, &group_id).await
    })
    .await
}

#[tauri::command]
pub async fn oopz_group_drag(
    area: String,
    groups: Vec<String>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    with_oopz(&state, move |api, cache, _| async move {
        api.drag_groups(&cache, &area, &groups).await
    })
    .await
}

#[tauri::command]
pub async fn oopz_channel_create(
    req: OopzChannelCreateReq,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<String> {
    with_oopz(&state, move |api, cache, _| async move {
        api.create_channel(&cache, &req).await
    })
    .await
}

#[tauri::command]
pub async fn oopz_channel_copy(
    area: String,
    channel: String,
    name: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<String> {
    with_oopz(&state, move |api, _, _| async move {
        api.copy_channel(&area, &channel, &name).await
    })
    .await
}

#[tauri::command]
pub async fn oopz_channel_delete(
    area: String,
    channel: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    with_oopz(&state, move |api, cache, _| async move {
        api.delete_channel(&area, &channel).await?;
        cache.remove_channel(channel.trim());
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn oopz_channel_drag(
    area: String,
    group_id: Option<String>,
    channel: String,
    channels: Vec<String>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    with_oopz(&state, move |api, cache, _| async move {
        api.drag_channel(&cache, &area, group_id.as_deref(), &channel, &channels)
            .await
    })
    .await
}

#[tauri::command]
pub async fn oopz_channel_drags_batch(
    area: String,
    groups: Vec<OopzChannelDragGroup>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    with_oopz(&state, move |api, cache, _| async move {
        api.drag_channels_batch(&cache, &area, &groups).await
    })
    .await
}

#[tauri::command]
pub async fn oopz_channel_setting_get(
    channel: String,
    area: Option<String>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<OopzChannelSetting> {
    with_oopz(&state, move |api, cache, _| async move {
        api.channel_setting_info(&cache, area.as_deref(), &channel)
            .await
    })
    .await
}

#[tauri::command]
pub async fn oopz_channel_setting_edit(
    req: OopzChannelSettingEdit,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<OopzChannelSetting> {
    with_oopz(&state, move |api, cache, _| async move {
        api.channel_setting_edit(&cache, &req).await
    })
    .await
}

#[tauri::command]
pub async fn oopz_private_member_search(
    area: String,
    keyword: String,
    page: Option<u32>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<Vec<OopzMemberItem>> {
    let p = page.unwrap_or(1);
    with_oopz(&state, move |api, cache, _| async move {
        api.search_private_members(&cache, &area, &keyword, p).await
    })
    .await
}
