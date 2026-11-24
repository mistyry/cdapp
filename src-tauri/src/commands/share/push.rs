use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use super::super::{AppState, VoiceState};
use crate::error::{AppError, AppResult};
use crate::share::bridge::{self, Source, SourceKind, volc};
use crate::share::push::{Request, Session, ShareEvent, Sink};
use crate::share::signaling::{Tier, Vendor};

#[derive(Default)]
pub struct ShareSlot {
    pub session: Option<Session>,
    pub generation: u64,
}

#[derive(Default)]
pub struct ShareState(pub tokio::sync::Mutex<ShareSlot>);

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SharePayload {
    generation: u64,
    event: ShareEvent,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareStart {
    channel_id: String,
    source_kind: SourceKind,
    source_id: String,
    #[serde(default)]
    source_pid: u32,
    resolution: u32,
    frame_rate: u32,
    #[serde(default)]
    audio: bool,
}

fn volc_ready() -> bool {
    matches!(
        crate::share::volc_sdk::status(),
        Some(crate::share::volc_sdk::Status::Ready { .. })
    )
}

fn agora_ready() -> bool {
    matches!(
        crate::share::agora_sdk::status(),
        Some(crate::share::agora_sdk::Status::Ready { .. })
    )
}

fn ready_for(vendor: Vendor) -> AppResult<()> {
    let ok = match vendor {
        Vendor::Volc => volc_ready(),
        Vendor::Agora => agora_ready(),
    };
    if ok {
        Ok(())
    } else {
        Err(AppError::Other("屏幕共享组件不可用".into()))
    }
}

pub(super) async fn ensure_vendor_ready(vendor: Vendor) -> AppResult<()> {
    match vendor {
        Vendor::Agora => crate::share::agora_sdk::ensure_ready().await,
        Vendor::Volc => ready_for(vendor),
    }
}

pub(super) async fn preview_open() -> AppResult<()> {
    if !volc_ready() {
        return Ok(());
    }
    tauri::async_runtime::spawn_blocking(volc::preview_open)
        .await
        .map_err(|e| AppError::Other(e.to_string()))?
        .map_err(|e| AppError::Other(e.to_string()))
}

pub(super) async fn preview_close() -> AppResult<()> {
    if !volc_ready() {
        return Ok(());
    }
    tauri::async_runtime::spawn_blocking(volc::preview_close)
        .await
        .map_err(|e| AppError::Other(e.to_string()))
}

pub(super) async fn sources() -> AppResult<Vec<Source>> {
    if volc_ready() {
        tauri::async_runtime::spawn_blocking(volc::sources)
            .await
            .map_err(|e| AppError::Other(e.to_string()))?
            .map_err(|e| AppError::Other(e.to_string()))
    } else {
        tauri::async_runtime::spawn_blocking(crate::share::source::system_sources)
            .await
            .map_err(|e| AppError::Other(e.to_string()))
    }
}

pub(super) async fn thumbnail(kind: SourceKind, id: String) -> AppResult<Option<String>> {
    let id = bridge::parse_id(&id).map_err(|e| AppError::Other(e.to_string()))?;
    tauri::async_runtime::spawn_blocking(move || {
        if volc_ready() {
            crate::share::source::thumbnail(kind, id)
                .or_else(|| crate::share::source::system_thumbnail(kind, id))
        } else {
            crate::share::source::system_thumbnail(kind, id)
        }
    })
    .await
    .map_err(|e| AppError::Other(e.to_string()))
}

pub(super) async fn start(
    params: ShareStart,
    app: AppHandle,
    state: &Mutex<AppState>,
    voice: &VoiceState,
    share: &ShareState,
) -> AppResult<u64> {
    start_inner(params, app, state, voice, share)
        .await
        .inspect_err(|e| log::warn!("屏幕共享开始失败：{e}"))
}

async fn start_inner(
    params: ShareStart,
    app: AppHandle,
    state: &Mutex<AppState>,
    voice: &VoiceState,
    share: &ShareState,
) -> AppResult<u64> {
    let source_id =
        bridge::parse_id(&params.source_id).map_err(|e| AppError::Other(e.to_string()))?;
    let (platform, voice_ended, rebuilt) = {
        let slot = voice.0.lock().await;
        match slot
            .session
            .as_ref()
            .filter(|s| s.channel_id == params.channel_id && !s.is_finished())
        {
            Some(s) => (s.platform, s.ended(), s.rebuilt()),
            None => return Err(AppError::Other("请先加入该语音频道".into())),
        }
    };
    let prepared = platform
        .backend()
        .prepare_share(state, &params.channel_id)
        .await?;
    ensure_vendor_ready(prepared.vendor).await?;
    let mut slot = share.0.lock().await;
    if let Some(old) = slot.session.take() {
        old.stop().await;
    }
    slot.generation += 1;
    let generation = slot.generation;
    let sink: Sink = Arc::new(move |event| {
        if let Err(e) = app.emit("share://event", SharePayload { generation, event }) {
            log::warn!("事件广播失败：{e}");
        }
    });
    slot.session = Some(Session::start(
        prepared.signaling,
        Request {
            channel_id: params.channel_id,
            user_id: prepared.user_id,
            source_kind: params.source_kind,
            source_id,
            source_pid: params.source_pid,
            tier: Tier {
                resolution: params.resolution,
                frame_rate: params.frame_rate,
                mode: 0,
            },
            audio: params.audio,
            vendor: prepared.vendor,
        },
        generation,
        sink,
        Box::pin(voice_ended.wait()),
        rebuilt,
    ));
    Ok(generation)
}

pub(super) async fn stop(share: &ShareState) -> AppResult<()> {
    let old = share.0.lock().await.session.take();
    if let Some(s) = old {
        s.stop().await;
    }
    Ok(())
}

pub(super) async fn update(
    generation: u64,
    resolution: u32,
    frame_rate: u32,
    share: &ShareState,
) -> AppResult<()> {
    let pending = {
        let slot = share.0.lock().await;
        let session = slot
            .session
            .as_ref()
            .filter(|s| s.generation == generation && !s.is_finished())
            .ok_or_else(|| AppError::Other("屏幕共享已结束".into()))
            .inspect_err(|e| log::warn!("屏幕共享改档失败：{e}"))?;
        session.update_request(Tier {
            resolution,
            frame_rate,
            mode: 0,
        })?
    };
    pending
        .await
        .map_err(|_| AppError::Other("屏幕共享已结束".into()))?
        .inspect_err(|e| log::warn!("屏幕共享改档失败：{e}"))
}
