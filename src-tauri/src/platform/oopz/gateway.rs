use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager};

use super::super::{GatewayEvent, Platform, ReadyKind};
use crate::commands::{
    AppState, GatewayStatus, emit_session_expired, expire_oopz, lock, oopz_api_and_cache,
    stop_voice_for, wake_voice,
};
use crate::error::AppResult;

fn preload_official_stickers(
    api: &crate::oopz::api::OopzApi,
    cache: &crate::oopz::cache::OopzCache,
) {
    if cache.official_stickers_loaded() {
        return;
    }
    let preload_api = api.clone();
    let preload_cache = cache.clone();
    tauri::async_runtime::spawn(async move {
        if let Ok(data) = preload_api.official_stickers().await {
            preload_cache.set_official_stickers(crate::oopz::api::parse_official_stickers(&data));
        }
    });
}

pub(super) fn start_gateway(app: AppHandle, state: &Mutex<AppState>) -> AppResult<()> {
    let (api, cache, cred) = oopz_api_and_cache(state)?;
    let uid = cred.uid;
    let signature = cred.signature;
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let wake = std::sync::Arc::new(tokio::sync::Notify::new());
    let generation = {
        let mut s = lock(state)?;
        if let Some(old) = s.oopz_gateway_stop.replace(stop_tx) {
            let _ = old.send(true);
        }
        s.oopz_gateway_wake = Some(wake.clone());
        s.oopz_gateway_gen += 1;
        s.oopz_gateway_gen
    };
    let current = {
        let app = app.clone();
        let uid = uid.clone();
        let signature = signature.clone();
        move || {
            app.state::<Mutex<AppState>>().lock().is_ok_and(|s| {
                s.oopz
                    .as_ref()
                    .is_some_and(|o| o.cred.uid == uid && o.cred.signature == signature)
                    && s.oopz_gateway_gen == generation
            })
        }
    };
    preload_official_stickers(&api, &cache);
    let ready_api = api.clone();
    let ready_cache = cache.clone();
    crate::oopz::gateway::spawn(api, cache, stop_rx, wake, move |ev| {
        let r = match ev {
            GatewayEvent::Ready { kind, .. } => {
                if !current() {
                    return;
                }
                crate::activity::wake(&app);
                preload_official_stickers(&ready_api, &ready_cache);
                if kind != ReadyKind::New {
                    wake_voice(&app, Platform::Oopz);
                }
                app.emit(
                    "gateway://status",
                    GatewayStatus::Ready {
                        platform: Platform::Oopz,
                        kind,
                    },
                )
            }
            GatewayEvent::Event(v) => {
                if !current() {
                    return;
                }
                app.emit("gateway://event", v)
            }
            GatewayEvent::Disconnected { reason, retry_in } => {
                if !current() {
                    return;
                }
                let retry_in_ms = u64::try_from(retry_in.as_millis()).unwrap_or(u64::MAX);
                app.emit(
                    "gateway://status",
                    GatewayStatus::Disconnected {
                        platform: Platform::Oopz,
                        reason,
                        retry_in_ms,
                    },
                )
            }
            GatewayEvent::Expired(message) => {
                if !expire_oopz(&app.state::<Mutex<AppState>>(), &uid, &signature) {
                    return;
                }
                stop_voice_for(&app, Some(Platform::Oopz));
                crate::activity::wake(&app);
                emit_session_expired(&app, Platform::Oopz, message)
            }
        };
        if let Err(e) = r {
            log::warn!("事件广播失败：{e}");
        }
    });
    Ok(())
}
