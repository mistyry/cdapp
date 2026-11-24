use std::sync::Mutex;

use tauri::State;

use super::{AppState, VoiceState};
use crate::error::AppResult;
use crate::kook::api::Api;
use crate::kook::auth::{self, QrStatus};

mod kook;
mod oopz;
#[cfg(test)]
mod tests;

pub use kook::Restore;
pub use oopz::OopzRestore;

#[tauri::command]
pub async fn restore_session(state: State<'_, Mutex<AppState>>) -> AppResult<Restore> {
    kook::restore_session(&state).await
}

#[tauri::command]
pub async fn sayings() -> AppResult<Vec<crate::kook::saying::Saying>> {
    crate::kook::saying::list(Api::new(None)?).await
}

#[tauri::command]
pub async fn login_qr_code() -> AppResult<String> {
    auth::qr_code(&Api::new(None)?).await
}

#[tauri::command]
pub async fn login_qr_poll(
    content: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<QrStatus> {
    kook::login_qr_poll(content, &state).await
}

#[tauri::command]
pub async fn login_qr_cancel(content: String) -> AppResult<()> {
    auth::qr_cancel(&Api::new(None)?, &content).await
}

#[tauri::command]
pub async fn logout(
    app: tauri::AppHandle,
    state: State<'_, Mutex<AppState>>,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    kook::logout(app, &state, &voice).await
}

#[tauri::command]
pub async fn sound_sync(
    progress: tauri::ipc::Channel<crate::kook::sound::Progress>,
) -> AppResult<crate::kook::sound::Summary> {
    let api = Api::new(None)?;
    crate::kook::sound::sync(&api, |p| {
        let _ = progress.send(p);
    })
    .await
}

#[tauri::command]
pub async fn denoise_sync() -> AppResult<()> {
    crate::kook::denoise_asset::sync(&Api::new(None)?).await
}

#[tauri::command]
pub async fn oopz_restore_session(state: State<'_, Mutex<AppState>>) -> AppResult<OopzRestore> {
    oopz::restore_session(&state).await
}

#[tauri::command]
pub async fn oopz_send_sms(
    phone: String,
    country_code: String,
    app: tauri::AppHandle,
    state: State<'_, Mutex<AppState>>,
    captcha: State<'_, crate::oopz::captcha::OopzCaptchaState>,
) -> AppResult<()> {
    oopz::send_sms(phone, country_code, &app, &state, &captcha).await
}

#[tauri::command]
pub async fn oopz_login_sms(
    phone: String,
    country_code: String,
    code: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<crate::oopz::api::OopzProfile> {
    oopz::login_sms(phone, country_code, code, &state).await
}

#[tauri::command]
pub async fn oopz_login_password(
    phone: String,
    country_code: String,
    password: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<crate::oopz::api::OopzProfile> {
    oopz::login_password(phone, country_code, password, &state).await
}

#[tauri::command]
pub async fn set_active_platform(
    platform: crate::platform::Platform,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    oopz::set_active_platform(platform, &state)
}

#[tauri::command]
pub async fn oopz_logout(
    app: tauri::AppHandle,
    state: State<'_, Mutex<AppState>>,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    oopz::logout(app, &state, &voice).await
}
