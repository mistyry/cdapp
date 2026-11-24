use std::sync::Mutex;

use tauri::{AppHandle, State};

use super::{AppState, lock, stop_oopz_gateway};
use crate::error::{AppError, AppResult};
use crate::platform::Platform;

#[tauri::command]
pub async fn gateway_start(
    platform: Option<Platform>,
    app: AppHandle,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    if let Some(p) = platform {
        return p.backend().start_gateway(app, &state).await;
    }
    let (has_kook, has_oopz) = {
        let s = lock(&state)?;
        (s.token.is_some(), s.oopz.is_some())
    };
    if !has_kook && !has_oopz {
        return Err(AppError::NotLoggedIn);
    }
    if has_kook {
        Platform::Kook
            .backend()
            .start_gateway(app.clone(), &state)
            .await?;
    }
    if has_oopz {
        Platform::Oopz.backend().start_gateway(app, &state).await?;
    }
    Ok(())
}

#[tauri::command]
pub async fn gateway_reconnect(
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let s = lock(&state)?;
    if matches!(platform, None | Some(Platform::Kook))
        && let Some(w) = s.gateway_wake.as_ref()
    {
        w.notify_one();
    }
    if matches!(platform, None | Some(Platform::Oopz))
        && let Some(w) = s.oopz_gateway_wake.as_ref()
    {
        w.notify_one();
    }
    Ok(())
}

#[tauri::command]
pub async fn gateway_stop(
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let mut s = lock(&state)?;
    if matches!(platform, None | Some(Platform::Kook)) {
        if let Some(stop) = s.gateway_stop.take() {
            let _ = stop.send(true);
        }
        s.gateway_wake = None;
        s.session_id = None;
    }
    if matches!(platform, None | Some(Platform::Oopz)) {
        stop_oopz_gateway(&mut s);
    }
    Ok(())
}

#[tauri::command]
pub async fn client_log(level: String, message: String) -> AppResult<()> {
    let level = match level.as_str() {
        "warn" => log::Level::Warn,
        "debug" => log::Level::Debug,
        _ => log::Level::Info,
    };
    let message: String = message.chars().take(500).collect();
    log::log!(target: "app", level, "{message}");
    Ok(())
}
