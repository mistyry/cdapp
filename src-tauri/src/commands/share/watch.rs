use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use super::super::{AppState, VoiceState};
use super::push::ensure_vendor_ready;
use crate::error::{AppError, AppResult};
use crate::share::watch::{Request, Session, StateSink, WatchState as WatchSessionState};

#[derive(Default)]
pub struct WatchSlot {
    pub session: Option<Session>,
    pub generation: u64,
}

#[derive(Default)]
pub struct WatchState(pub tokio::sync::Mutex<WatchSlot>);

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct WatchPayload {
    generation: u64,
    state: WatchSessionState,
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn start(
    channel_id: String,
    liver: String,
    volume: u16,
    frames: tauri::ipc::Channel<tauri::ipc::InvokeResponseBody>,
    app: AppHandle,
    state: &Mutex<AppState>,
    voice: &VoiceState,
    watch: &WatchState,
) -> AppResult<u64> {
    start_inner(channel_id, liver, volume, frames, app, state, voice, watch)
        .await
        .inspect_err(|e| log::warn!("观看屏幕共享失败：{e}"))
}

#[allow(clippy::too_many_arguments)]
async fn start_inner(
    channel_id: String,
    liver: String,
    volume: u16,
    frames: tauri::ipc::Channel<tauri::ipc::InvokeResponseBody>,
    app: AppHandle,
    state: &Mutex<AppState>,
    voice: &VoiceState,
    watch: &WatchState,
) -> AppResult<u64> {
    let (platform, voice_ended, rebuilt) = {
        let slot = voice.0.lock().await;
        match slot
            .session
            .as_ref()
            .filter(|s| s.channel_id == channel_id && !s.is_finished())
        {
            Some(s) => (s.platform, s.ended(), s.rebuilt()),
            None => return Err(AppError::Other("请先加入该语音频道".into())),
        }
    };
    let prepared = platform.backend().prepare_watch(state, &channel_id).await?;
    let watch_vendor = prepared.vendor.or_else(|| {
        (liver == prepared.user_id)
            .then(crate::share::push::live_vendor)
            .flatten()
    });
    if let Some(vendor) = watch_vendor {
        ensure_vendor_ready(vendor).await?;
    }
    let mut slot = watch.0.lock().await;
    if let Some(old) = slot.session.take() {
        old.stop().await;
    }
    slot.generation += 1;
    let generation = slot.generation;
    let sink: StateSink = Arc::new(move |s| {
        if let Err(e) = app.emit(
            "watch://event",
            WatchPayload {
                generation,
                state: s,
            },
        ) {
            log::warn!("事件广播失败：{e}");
        }
    });
    let frame_sink = Box::new(move |msg: Vec<u8>| {
        frames
            .send(tauri::ipc::InvokeResponseBody::Raw(msg))
            .map_err(|e| e.to_string())
    });
    log::info!("开始观看屏幕共享");
    slot.session = Some(Session::start(
        prepared.signaling,
        Request {
            channel_id,
            user_id: prepared.user_id,
            liver,
            volume: volume.min(crate::audio::mixer::MAX_VOLUME),
        },
        generation,
        sink,
        frame_sink,
        Box::pin(voice_ended.wait()),
        rebuilt,
    ));
    Ok(generation)
}

pub(super) async fn stop(watch: &WatchState) -> AppResult<()> {
    let old = watch.0.lock().await.session.take();
    if let Some(s) = old {
        s.stop().await;
    }
    Ok(())
}

pub(super) async fn key_frame(generation: u64, watch: &WatchState) -> AppResult<()> {
    let slot = watch.0.lock().await;
    if let Some(s) = slot
        .session
        .as_ref()
        .filter(|s| s.generation == generation && !s.is_finished())
    {
        s.key_frame();
    }
    Ok(())
}

pub(super) async fn volume(generation: u64, percent: u16, watch: &WatchState) -> AppResult<()> {
    let slot = watch.0.lock().await;
    let s = slot
        .session
        .as_ref()
        .filter(|s| s.generation == generation && !s.is_finished())
        .ok_or_else(|| AppError::Other("观看已结束".into()))?;
    s.set_volume(percent.min(crate::audio::mixer::MAX_VOLUME));
    Ok(())
}

pub(super) async fn redirect(
    generation: u64,
    frames: tauri::ipc::Channel<tauri::ipc::InvokeResponseBody>,
    watch: &WatchState,
) -> AppResult<()> {
    let slot = watch.0.lock().await;
    let s = slot
        .session
        .as_ref()
        .filter(|s| s.generation == generation && !s.is_finished())
        .ok_or_else(|| AppError::Other("观看已结束".into()))?;
    s.redirect(Box::new(move |msg: Vec<u8>| {
        frames
            .send(tauri::ipc::InvokeResponseBody::Raw(msg))
            .map_err(|e| e.to_string())
    }));
    log::info!("屏幕共享画面改发到新窗口");
    Ok(())
}
