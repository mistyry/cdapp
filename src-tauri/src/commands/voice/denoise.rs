use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager};

use super::super::{AppState, VoiceSlot, VoiceState, lock, sync_denoise_auth};
use crate::audio::denoise::{Denoise, Mode};
use crate::error::AppResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DenoisePlan {
    None,
    UseAgora,
    FallbackRnnoise,
}

pub(super) fn plan_denoise(any_logged: bool, on: bool, mode: Mode) -> DenoisePlan {
    if !on || mode != Mode::Agora {
        return DenoisePlan::None;
    }
    if any_logged {
        DenoisePlan::UseAgora
    } else {
        DenoisePlan::FallbackRnnoise
    }
}

pub(super) fn refresh_denoise_auth(state: &Mutex<AppState>) -> bool {
    lock(state).is_ok_and(|s| sync_denoise_auth(&s))
}

pub(super) fn still_wants_agora(slot: &VoiceSlot) -> bool {
    slot.denoise.mode() == Mode::Agora && (slot.denoise.on() || !slot.denoised.is_empty())
}

fn emit_denoise_fallback(app: &AppHandle, reason: &str) {
    if let Err(e) = app.emit("denoise://fallback", reason) {
        log::warn!("事件广播失败：{e}");
    }
}

fn ensure_ready_bg(app: AppHandle) {
    if crate::audio::denoise::ready() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        if let Err(e) = crate::audio::denoise::sync().await {
            log::warn!("Agora 降噪模块加载失败：{e}");
            let active = match app.try_state::<VoiceState>() {
                Some(voice) => {
                    let slot = voice.0.lock().await;
                    still_wants_agora(&slot)
                }
                None => true,
            };
            if active {
                emit_denoise_fallback(&app, &e.to_string());
            }
        }
    });
}

pub(super) fn apply_denoise_auth_with(
    any_logged: bool,
    on: bool,
    mode: Mode,
    ensure_ready: impl FnOnce(),
    on_fallback: impl FnOnce(&str),
) {
    match plan_denoise(any_logged, on, mode) {
        DenoisePlan::None => {}
        DenoisePlan::UseAgora => ensure_ready(),
        DenoisePlan::FallbackRnnoise => on_fallback("未登录账号"),
    }
}

pub(super) fn apply_denoise_auth(any_logged: bool, on: bool, mode: Mode, app: &AppHandle) {
    apply_denoise_auth_with(
        any_logged,
        on,
        mode,
        || ensure_ready_bg(app.clone()),
        |reason| emit_denoise_fallback(app, reason),
    );
}

pub(super) async fn need_auth(app: &AppHandle, state: &Mutex<AppState>, voice: &VoiceState) {
    let d = voice.0.lock().await.denoise.clone();
    let any_logged = refresh_denoise_auth(state);
    apply_denoise_auth(any_logged, d.on(), d.mode(), app);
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
    ensure_ready: impl FnOnce(),
    on_fallback: impl FnOnce(&str),
) -> AppResult<()> {
    let mode = {
        let mut slot = voice.0.lock().await;
        if on {
            slot.denoised.insert(user_id.clone());
        } else {
            slot.denoised.remove(&user_id);
        }
        if let Some(s) = slot.session.as_ref().filter(|s| !s.is_finished()) {
            s.control().set_peer_denoise(user_id, on);
        }
        slot.denoise.mode()
    };
    if on {
        let any_logged = {
            let s = lock(state)?;
            sync_denoise_auth(&s)
        };
        if any_logged && mode == Mode::Agora {
            crate::audio::denoise::retry_agora();
        }
        apply_denoise_auth_with(any_logged, true, mode, ensure_ready, on_fallback);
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
        || ensure_ready_bg(app.clone()),
        |reason| emit_denoise_fallback(&app, reason),
    )
    .await
}

pub(super) async fn set_denoise_with<E, Fut, F, P>(
    on: bool,
    mode: Option<Mode>,
    state: &Mutex<AppState>,
    voice: &VoiceState,
    ensure_ready: E,
    on_fallback: F,
    persist: P,
) -> AppResult<bool>
where
    E: FnOnce() -> Fut,
    Fut: Future<Output = AppResult<()>>,
    F: FnOnce(&str),
    P: FnOnce(&VoiceSlot),
{
    let (seq, mode, any_on) = {
        let mut slot = voice.0.lock().await;
        slot.denoise_seq = slot.denoise_seq.wrapping_add(1);
        (
            slot.denoise_seq,
            mode.unwrap_or_else(|| slot.denoise.mode()),
            on || !slot.denoised.is_empty(),
        )
    };
    let any_logged = {
        let s = lock(state)?;
        sync_denoise_auth(&s)
    };
    let plan = plan_denoise(any_logged, any_on, mode);
    match plan {
        DenoisePlan::None => {}
        DenoisePlan::UseAgora => ensure_ready().await?,
        DenoisePlan::FallbackRnnoise => on_fallback("未登录账号"),
    }
    let slot = voice.0.lock().await;
    if slot.denoise_seq != seq {
        return Ok(false);
    }
    if plan == DenoisePlan::UseAgora {
        crate::audio::denoise::retry_agora();
    }
    slot.denoise.set_mode(mode);
    slot.denoise.set(on);
    persist(&slot);
    Ok(plan == DenoisePlan::UseAgora)
}

pub(super) async fn set_denoise(
    on: bool,
    mode: Option<Mode>,
    app: AppHandle,
    state: &Mutex<AppState>,
    voice: &VoiceState,
) -> AppResult<()> {
    let want_agora = set_denoise_with(
        on,
        mode,
        state,
        voice,
        || async { Ok(()) },
        |reason| emit_denoise_fallback(&app, reason),
        VoiceSlot::persist,
    )
    .await?;
    if want_agora {
        ensure_ready_bg(app);
    }
    Ok(())
}
