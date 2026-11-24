use std::sync::Mutex;

use tauri::{AppHandle, Emitter};

use super::super::{AppState, VoiceSlot, VoiceState, lock, resolve_platform};
use crate::audio::denoise::{Denoise, Mode};
use crate::error::AppResult;
use crate::platform::Platform;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DenoisePlan {
    None,
    EnsureKook,
    FallbackRnnoise,
}

pub(super) fn plan_denoise(
    kook_logged: bool,
    platform: Platform,
    on: bool,
    mode: Mode,
) -> DenoisePlan {
    if !on || mode != Mode::Kook {
        return DenoisePlan::None;
    }
    if kook_logged && platform == Platform::Kook {
        DenoisePlan::EnsureKook
    } else {
        DenoisePlan::FallbackRnnoise
    }
}

fn denoise_fallback_reason(kook_logged: bool) -> &'static str {
    if kook_logged {
        "当前平台不支持 KOOK 降噪"
    } else {
        "未登录 KOOK"
    }
}

fn emit_denoise_fallback(app: &AppHandle, reason: &str) {
    if let Err(e) = app.emit("denoise://fallback", reason) {
        log::warn!("事件广播失败：{e}");
    }
}

fn apply_fallback_rnnoise(kook_logged: bool, on_fallback: impl FnOnce(&str)) {
    crate::audio::denoise::set_license(None);
    on_fallback(denoise_fallback_reason(kook_logged));
}

pub(super) fn apply_denoise_prefetch_with(
    kook_logged: bool,
    platform: Platform,
    on: bool,
    mode: Mode,
    ensure: impl FnOnce(Mode),
    on_fallback: impl FnOnce(&str),
) {
    match plan_denoise(kook_logged, platform, on, mode) {
        DenoisePlan::None => {}
        DenoisePlan::EnsureKook => ensure(mode),
        DenoisePlan::FallbackRnnoise => apply_fallback_rnnoise(kook_logged, on_fallback),
    }
}

pub(super) fn apply_denoise_prefetch(
    kook_logged: bool,
    platform: Platform,
    on: bool,
    mode: Mode,
    ensure: impl FnOnce(Mode),
    app: &AppHandle,
) {
    apply_denoise_prefetch_with(kook_logged, platform, on, mode, ensure, |reason| {
        emit_denoise_fallback(app, reason);
    });
}

pub(super) async fn need_license(app: &AppHandle, state: &Mutex<AppState>, voice: &VoiceState) {
    let (platform, d) = {
        let slot = voice.0.lock().await;
        let p = slot
            .current_platform()
            .or_else(|| resolve_platform(state, None).ok())
            .unwrap_or_default();
        (p, slot.denoise.clone())
    };
    let kook_logged = lock(state).is_ok_and(|s| s.token.is_some());
    apply_denoise_prefetch(
        kook_logged,
        platform,
        d.on(),
        d.mode(),
        |m| Platform::Kook.backend().prefetch_denoise_license(state, m),
        app,
    );
}

pub fn watch_denoise(app: &AppHandle, denoise: &Denoise) {
    let app = app.clone();
    denoise.on_fail(Box::new(move |reason| {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            emit_denoise_fallback(&app, &reason);
        });
    }));
}

pub(super) async fn set_peer_denoise_with(
    user_id: String,
    on: bool,
    state: &Mutex<AppState>,
    voice: &VoiceState,
    ensure: impl FnOnce(Platform, Mode),
    on_fallback: impl FnOnce(&str),
) -> AppResult<()> {
    let (live_platform, mode) = {
        let mut slot = voice.0.lock().await;
        if on {
            slot.denoised.insert(user_id.clone());
        } else {
            slot.denoised.remove(&user_id);
        }
        if let Some(s) = slot.session.as_ref().filter(|s| !s.is_finished()) {
            s.control().set_peer_denoise(user_id, on);
        }
        (slot.current_platform(), slot.denoise.mode())
    };
    if on {
        let platform = live_platform
            .or_else(|| resolve_platform(state, None).ok())
            .unwrap_or_default();
        let kook_logged = lock(state)?.token.is_some();
        apply_denoise_prefetch_with(
            kook_logged,
            platform,
            true,
            mode,
            |m| ensure(platform, m),
            on_fallback,
        );
    }
    Ok(())
}

pub(super) async fn set_peer_denoise(
    user_id: String,
    on: bool,
    app: AppHandle,
    state: &Mutex<AppState>,
    voice: &VoiceState,
) -> AppResult<()> {
    set_peer_denoise_with(
        user_id,
        on,
        state,
        voice,
        |platform, m| platform.backend().prefetch_denoise_license(state, m),
        |reason| emit_denoise_fallback(&app, reason),
    )
    .await
}

pub(super) async fn set_denoise_with<E, Fut, F, P>(
    on: bool,
    mode: Option<Mode>,
    state: &Mutex<AppState>,
    voice: &VoiceState,
    ensure_license: E,
    on_fallback: F,
    persist: P,
) -> AppResult<()>
where
    E: FnOnce(Mode) -> Fut,
    Fut: Future<Output = AppResult<()>>,
    F: FnOnce(&str),
    P: FnOnce(&VoiceSlot),
{
    let (seq, live_platform, mode, any_on) = {
        let mut slot = voice.0.lock().await;
        slot.denoise_seq = slot.denoise_seq.wrapping_add(1);
        (
            slot.denoise_seq,
            slot.current_platform(),
            mode.unwrap_or_else(|| slot.denoise.mode()),
            on || !slot.denoised.is_empty(),
        )
    };
    let platform = live_platform
        .or_else(|| resolve_platform(state, None).ok())
        .unwrap_or_default();
    let kook_logged = lock(state)?.token.is_some();
    match plan_denoise(kook_logged, platform, any_on, mode) {
        DenoisePlan::None => {}
        DenoisePlan::EnsureKook => {
            ensure_license(mode).await?;
        }
        DenoisePlan::FallbackRnnoise => apply_fallback_rnnoise(kook_logged, on_fallback),
    }
    let slot = voice.0.lock().await;
    if slot.denoise_seq != seq {
        return Ok(());
    }
    crate::audio::denoise::retry_kook();
    slot.denoise.set_mode(mode);
    slot.denoise.set(on);
    persist(&slot);
    Ok(())
}

pub(super) async fn set_denoise(
    on: bool,
    mode: Option<Mode>,
    app: AppHandle,
    state: &Mutex<AppState>,
    voice: &VoiceState,
) -> AppResult<()> {
    set_denoise_with(
        on,
        mode,
        state,
        voice,
        |m| Platform::Kook.backend().ensure_denoise_license(state, m),
        |reason| emit_denoise_fallback(&app, reason),
        VoiceSlot::persist,
    )
    .await
}
