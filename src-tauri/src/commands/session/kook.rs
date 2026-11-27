use std::sync::Mutex;

use serde::Serialize;
use serde_json::Value;

use super::super::{AppState, VoiceSlot, VoiceState, lock, reset, stop_share, sync_denoise_auth};
use crate::error::{AppError, AppResult};
use crate::kook::api::Api;
use crate::kook::auth::{self, QrStatus};
use crate::platform::Platform;
use crate::voice::VoiceSession;

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Restore {
    None,
    Ready { me: Value },
    Expired { message: String },
}

pub(super) async fn restore_session(state: &Mutex<AppState>) -> AppResult<Restore> {
    let Some(token) = auth::load_token()? else {
        return Ok(Restore::None);
    };
    let r = Api::new(Some(token.clone()))?.me().await;
    let mut s = lock(state)?;
    let superseded = s.token.as_deref().is_some_and(|t| t != token)
        || auth::load_token()?.as_deref() != Some(token.as_str());
    match r {
        _ if superseded => Ok(Restore::None),
        Ok(me) => {
            s.token = Some(token);
            s.gate.me = crate::kook::model::id_str(me.get("id"));
            if s.active_platform.is_none() {
                s.active_platform = Some(Platform::Kook);
            }
            sync_denoise_auth(&s);
            Ok(Restore::Ready { me })
        }
        Err(AppError::Unauthorized(message)) => {
            if s.token.is_none() {
                sync_denoise_auth(&s);
                auth::clear_token()?;
            }
            Ok(Restore::Expired { message })
        }
        Err(e) => Err(e),
    }
}

pub(super) async fn finish_qr_poll_with<F, Fut, S>(
    state: &Mutex<AppState>,
    status: QrStatus,
    token: Option<String>,
    mut fetch_me: F,
    save_token: S,
) -> AppResult<QrStatus>
where
    F: FnMut(String) -> Fut,
    Fut: Future<Output = AppResult<Value>>,
    S: FnOnce(&str) -> AppResult<()>,
{
    match (status, token) {
        (QrStatus::Confirmed { .. }, Some(token)) => {
            let me = match fetch_me(token.clone()).await {
                Ok(me) => me,
                Err(e @ AppError::Unauthorized(_)) => return Err(e),
                Err(_) => fetch_me(token.clone()).await?,
            };
            let mut s = lock(state)?;
            save_token(&token)?;
            s.token = Some(token);
            s.gate.me = crate::kook::model::id_str(me.get("id"));
            s.active_platform = Some(Platform::Kook);
            sync_denoise_auth(&s);
            Ok(QrStatus::Confirmed { me: Some(me) })
        }
        (QrStatus::Confirmed { .. }, None) => Err(AppError::Format("登录响应缺少凭据".into())),
        (other, _) => Ok(other),
    }
}

pub(super) async fn login_qr_poll(content: String, state: &Mutex<AppState>) -> AppResult<QrStatus> {
    let (status, token) = auth::qr_poll(&Api::new(None)?, &content).await?;
    finish_qr_poll_with(
        state,
        status,
        token,
        |tok| async move { Api::new(Some(tok))?.me().await },
        auth::save_token,
    )
    .await
}

pub(super) fn take_platform_voice_on_logout(
    slot: &mut VoiceSlot,
    platform: Platform,
    all_logged_out: bool,
) -> Option<VoiceSession> {
    if all_logged_out {
        slot.reset_account();
    }
    let matched = slot
        .session
        .as_ref()
        .is_some_and(|sess| sess.platform == platform);
    if matched {
        slot.talk.set(false);
        slot.stop_test();
        slot.session.take()
    } else {
        if all_logged_out {
            slot.stop_test();
        }
        None
    }
}

pub(super) async fn logout(
    app: tauri::AppHandle,
    state: &Mutex<AppState>,
    voice: &VoiceState,
) -> AppResult<()> {
    let (all_logged_out, cleared) = crate::activity::clear_kook_on_logout(&app, || {
        let Ok(mut s) = lock(state) else {
            return (None, None, false, Err(AppError::Other("状态锁损坏".into())));
        };
        let token = s.token.clone();
        let session_id = s.session_id.clone();
        reset(&mut s);
        (
            token,
            session_id,
            s.token.is_none(),
            Ok((s.oopz.is_none(), auth::clear_token())),
        )
    })
    .await?;
    let old = {
        let mut slot = voice.0.lock().await;
        take_platform_voice_on_logout(&mut slot, Platform::Kook, all_logged_out)
    };
    if let Some(v) = old {
        tokio::join!(stop_share(&app), v.leave());
    }
    cleared
}
