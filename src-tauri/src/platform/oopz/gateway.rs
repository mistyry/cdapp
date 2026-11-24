use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager};

use super::super::{GatewayEvent, Platform, ReadyKind};
use crate::commands::{
    AppState, GatewayStatus, emit_session_expired, expire_oopz, lock, oopz_api_and_cache,
    stop_voice_for, wake_voice,
};
use crate::error::AppResult;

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
    crate::oopz::gateway::spawn(api, cache, stop_rx, wake, move |ev| {
        let r = match ev {
            GatewayEvent::Ready { kind, .. } => {
                if !current() {
                    return;
                }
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
                emit_session_expired(&app, Platform::Oopz, message)
            }
        };
        if let Err(e) = r {
            log::warn!("事件广播失败：{e}");
        }
    });
    Ok(())
}
