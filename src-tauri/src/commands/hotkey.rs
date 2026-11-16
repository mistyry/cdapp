use tauri::{AppHandle, Manager, Wry};

use crate::error::AppResult;
use crate::hotkey::{self, Entry, Hotkeys};

#[tauri::command]
pub async fn hotkey_list(app: AppHandle) -> AppResult<Vec<Entry>> {
    app.state::<Hotkeys<Wry>>().entries()
}

#[tauri::command]
pub async fn hotkey_bind(
    action: String,
    keys: Option<String>,
    app: AppHandle,
) -> AppResult<Vec<Entry>> {
    hotkey::bind(&app, &action, keys.as_deref())
}

#[tauri::command]
pub async fn hotkey_reload(app: AppHandle) -> AppResult<Vec<Entry>> {
    hotkey::reload(&app)
}

#[tauri::command]
pub async fn hotkey_suspend(on: bool, token: u64, app: AppHandle) -> AppResult<Vec<Entry>> {
    hotkey::suspend(&app, on, token)
}

#[tauri::command]
pub async fn hotkey_held(action: String, app: AppHandle) -> AppResult<bool> {
    Ok(app.state::<Hotkeys<Wry>>().held(&action))
}
