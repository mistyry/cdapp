use tauri::AppHandle;

use crate::activity::{ActivityPrefs, ActivityStatus, CustomActivityItem, RunningAppCandidate};
use crate::error::{AppError, AppResult};

#[tauri::command]
pub async fn activity_prefs(app: AppHandle) -> AppResult<ActivityPrefs> {
    crate::activity::prefs(&app)
}

#[tauri::command]
pub async fn set_activity_prefs(app: AppHandle, prefs: ActivityPrefs) -> AppResult<ActivityPrefs> {
    tauri::async_runtime::spawn_blocking(move || crate::activity::set_prefs(&app, prefs))
        .await
        .map_err(|e| AppError::Other(e.to_string()))?
}

#[tauri::command]
pub async fn activity_status(app: AppHandle) -> AppResult<ActivityStatus> {
    crate::activity::status(&app)
}

#[tauri::command]
pub async fn activity_running_processes(app: AppHandle) -> AppResult<Vec<RunningAppCandidate>> {
    crate::activity::running_processes(&app).await
}

#[tauri::command]
pub async fn activity_custom_games(app: AppHandle) -> AppResult<Vec<CustomActivityItem>> {
    crate::activity::custom_games(&app).await
}

#[tauri::command]
pub async fn activity_save_custom_game(
    app: AppHandle,
    process_name: String,
    display_name: String,
    preserve_hidden: Option<bool>,
) -> AppResult<Vec<CustomActivityItem>> {
    crate::activity::save_custom_game(
        &app,
        process_name,
        display_name,
        preserve_hidden.unwrap_or(false),
    )
    .await
}

#[tauri::command]
pub async fn activity_set_custom_game_hidden(
    app: AppHandle,
    process_name: String,
    hidden: bool,
) -> AppResult<Vec<CustomActivityItem>> {
    crate::activity::set_custom_game_hidden(&app, process_name, hidden).await
}

#[tauri::command]
pub async fn activity_delete_custom_game(
    app: AppHandle,
    process_name: String,
) -> AppResult<Vec<CustomActivityItem>> {
    crate::activity::delete_custom_game(&app, process_name).await
}
