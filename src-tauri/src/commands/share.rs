#[cfg(windows)]
use std::sync::Mutex;

use serde::Serialize;
use serde_json::Value;
#[cfg(windows)]
use tauri::AppHandle;
use tauri::State;

use super::AppState;
#[cfg(windows)]
use super::{VoiceState, resolve_platform};
#[cfg(windows)]
use crate::error::AppError;
use crate::error::AppResult;
use crate::platform::Platform;
#[cfg(windows)]
use crate::share::bridge::{Source, SourceKind};

#[cfg(windows)]
mod pip;
#[cfg(windows)]
mod push;
#[cfg(windows)]
mod watch;

#[cfg(windows)]
pub use pip::{PipId, PipState};
#[cfg(windows)]
pub use push::{ShareStart, ShareState};
#[cfg(windows)]
pub use watch::WatchState;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ShareSdk {
    Ready { version: String },
    Unavailable { message: String },
}

#[tauri::command]
pub async fn share_sdk_sync(
    platform: Option<Platform>,
    state: State<'_, std::sync::Mutex<AppState>>,
) -> AppResult<ShareSdk> {
    #[cfg(windows)]
    {
        if resolve_platform(&state, platform).ok() == Some(Platform::Oopz) {
            return Ok(crate::share::agora_sdk::sync().await);
        }
        let s = crate::share::volc_sdk::sync().await;
        if matches!(s, ShareSdk::Ready { .. }) {
            tauri::async_runtime::spawn(crate::share::agora_sdk::sync());
        }
        Ok(s)
    }
    #[cfg(not(windows))]
    {
        let _ = (platform, state);
        Ok(ShareSdk::Unavailable {
            message: "当前系统暂不支持屏幕共享".into(),
        })
    }
}

#[tauri::command]
pub async fn share_telemetry() -> AppResult<Value> {
    #[cfg(windows)]
    {
        serde_json::to_value(crate::share::bridge::agora::telemetry())
            .map_err(|e| AppError::Other(e.to_string()))
    }
    #[cfg(not(windows))]
    {
        Ok(serde_json::json!({
            "pushing": false,
            "watching": false,
            "voiceActive": false,
            "voiceUid": 0,
            "voiceRttMs": 0,
            "voiceTxKbps": 0,
            "voiceRxKbps": 0,
            "voiceTxLoss": 0,
            "voiceRxLoss": 0,
            "voicePcmInFrames": 0,
            "voicePcmOutFrames": 0,
            "pushKbps": 0,
            "pushFps": 0,
            "watchKbps": 0
        }))
    }
}

#[cfg(windows)]
#[tauri::command]
pub async fn share_preview_open() -> AppResult<()> {
    push::preview_open().await
}

#[cfg(windows)]
#[tauri::command]
pub async fn share_preview_close() -> AppResult<()> {
    push::preview_close().await
}

#[cfg(windows)]
#[tauri::command]
pub async fn share_sources() -> AppResult<Vec<Source>> {
    push::sources().await
}

#[cfg(windows)]
#[tauri::command]
pub async fn share_thumbnail(kind: SourceKind, id: String) -> AppResult<Option<String>> {
    push::thumbnail(kind, id).await
}

#[cfg(windows)]
#[tauri::command]
pub async fn share_start(
    params: ShareStart,
    app: AppHandle,
    state: State<'_, Mutex<AppState>>,
    voice: State<'_, VoiceState>,
    share: State<'_, ShareState>,
) -> AppResult<u64> {
    push::start(params, app, &state, &voice, &share).await
}

#[cfg(windows)]
#[tauri::command]
pub async fn share_stop(share: State<'_, ShareState>) -> AppResult<()> {
    push::stop(&share).await
}

#[cfg(windows)]
#[tauri::command]
pub async fn share_update(
    generation: u64,
    resolution: u32,
    frame_rate: u32,
    share: State<'_, ShareState>,
) -> AppResult<()> {
    push::update(generation, resolution, frame_rate, &share).await
}

#[cfg(windows)]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn watch_start(
    channel_id: String,
    liver: String,
    volume: u16,
    frames: tauri::ipc::Channel<tauri::ipc::InvokeResponseBody>,
    app: AppHandle,
    state: State<'_, Mutex<AppState>>,
    voice: State<'_, VoiceState>,
    watch: State<'_, WatchState>,
) -> AppResult<u64> {
    watch::start(
        channel_id, liver, volume, frames, app, &state, &voice, &watch,
    )
    .await
}

#[cfg(windows)]
#[tauri::command]
pub async fn watch_stop(watch: State<'_, WatchState>) -> AppResult<()> {
    watch::stop(&watch).await
}

#[cfg(windows)]
#[tauri::command]
pub async fn watch_key_frame(generation: u64, watch: State<'_, WatchState>) -> AppResult<()> {
    watch::key_frame(generation, &watch).await
}

#[cfg(windows)]
#[tauri::command]
pub async fn watch_volume(
    generation: u64,
    percent: u16,
    watch: State<'_, WatchState>,
) -> AppResult<()> {
    watch::volume(generation, percent, &watch).await
}

#[cfg(windows)]
#[tauri::command]
pub async fn watch_redirect(
    generation: u64,
    frames: tauri::ipc::Channel<tauri::ipc::InvokeResponseBody>,
    watch: State<'_, WatchState>,
) -> AppResult<()> {
    watch::redirect(generation, frames, &watch).await
}

#[cfg(windows)]
#[tauri::command]
pub async fn watch_pip_open(
    generation: u64,
    seq: u64,
    app: AppHandle,
    pips: State<'_, PipState>,
) -> AppResult<()> {
    pip::open(generation, seq, app, &pips).await
}

#[cfg(windows)]
#[tauri::command]
pub async fn watch_pip_current(pips: State<'_, PipState>) -> AppResult<Option<PipId>> {
    Ok(pips.current())
}

#[cfg(windows)]
#[tauri::command]
pub async fn watch_pip_ratio(
    width: u32,
    height: u32,
    app: AppHandle,
    pips: State<'_, PipState>,
) -> AppResult<()> {
    pip::ratio(width, height, &app, &pips)
}

#[cfg(windows)]
#[tauri::command]
pub async fn watch_pip_close(app: AppHandle, pips: State<'_, PipState>) -> AppResult<()> {
    pip::close(&app, &pips)
}
