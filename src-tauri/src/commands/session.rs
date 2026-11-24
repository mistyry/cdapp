use std::sync::{Mutex, OnceLock};

use serde::Serialize;
use serde_json::Value;
use tauri::State;

use super::{AppState, VoiceState, lock};
use crate::error::{AppError, AppResult};
use crate::kook::api::Api;
use crate::kook::auth::{self, QrStatus};

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Restore {
    None,
    Ready { me: Value },
    Expired { message: String },
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum OopzRestore {
    None,
    Ready { me: crate::oopz::api::OopzProfile },
    Expired { message: String },
}

#[tauri::command]
pub async fn restore_session(state: State<'_, Mutex<AppState>>) -> AppResult<Restore> {
    let Some(token) = auth::load_token()? else {
        return Ok(Restore::None);
    };
    let r = Api::new(Some(token.clone()))?.me().await;
    let mut s = lock(&state)?;
    let superseded = s.token.as_deref().is_some_and(|t| t != token)
        || auth::load_token()?.as_deref() != Some(token.as_str());
    match r {
        _ if superseded => Ok(Restore::None),
        Ok(me) => {
            s.token = Some(token);
            s.gate.me = crate::kook::model::id_str(me.get("id"));
            if s.active_platform.is_none() {
                s.active_platform = Some(crate::platform::Platform::Kook);
            }
            Ok(Restore::Ready { me })
        }
        Err(AppError::Unauthorized(message)) => {
            if s.token.is_none() {
                crate::audio::denoise::set_license(None);
                auth::clear_token()?;
            }
            Ok(Restore::Expired { message })
        }
        Err(e) => Err(e),
    }
}

#[tauri::command]
pub async fn sayings() -> AppResult<Vec<crate::kook::saying::Saying>> {
    crate::kook::saying::list(Api::new(None)?).await
}

#[tauri::command]
pub async fn login_qr_code() -> AppResult<String> {
    auth::qr_code(&Api::new(None)?).await
}

async fn finish_qr_poll_with<F, Fut, S>(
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
            s.active_platform = Some(crate::platform::Platform::Kook);
            Ok(QrStatus::Confirmed { me: Some(me) })
        }
        (QrStatus::Confirmed { .. }, None) => Err(AppError::Format("登录响应缺少凭据".into())),
        (other, _) => Ok(other),
    }
}

#[tauri::command]
pub async fn login_qr_poll(
    content: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<QrStatus> {
    let (status, token) = auth::qr_poll(&Api::new(None)?, &content).await?;
    finish_qr_poll_with(
        &state,
        status,
        token,
        |tok| async move { Api::new(Some(tok))?.me().await },
        auth::save_token,
    )
    .await
}

#[tauri::command]
pub async fn login_qr_cancel(content: String) -> AppResult<()> {
    auth::qr_cancel(&Api::new(None)?, &content).await
}

fn take_platform_voice_on_logout(
    slot: &mut super::VoiceSlot,
    platform: crate::platform::Platform,
    all_logged_out: bool,
) -> Option<crate::voice::VoiceSession> {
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

#[tauri::command]
pub async fn logout(
    app: tauri::AppHandle,
    state: State<'_, Mutex<AppState>>,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    let (all_logged_out, cleared) = {
        let mut s = lock(&state)?;
        super::reset(&mut s);
        (s.oopz.is_none(), auth::clear_token())
    };
    let old = {
        let mut slot = voice.0.lock().await;
        take_platform_voice_on_logout(&mut slot, crate::platform::Platform::Kook, all_logged_out)
    };
    if let Some(v) = old {
        tokio::join!(super::stop_share(&app), v.leave());
    }
    cleared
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

fn validate_phone(phone: &str, country_code: &str) -> AppResult<(String, String)> {
    let cc = country_code.trim();
    let cc_ok = cc.strip_prefix('+').is_some_and(|rest| {
        (1..=4).contains(&rest.len()) && rest.bytes().all(|b| b.is_ascii_digit())
    });
    if !cc_ok {
        return Err(AppError::Other("国家区号格式无效".into()));
    }
    let digits = phone.trim();
    let digits_ok = digits.bytes().all(|b| b.is_ascii_digit())
        && if cc == "+86" {
            digits.len() == 11 && digits.starts_with('1')
        } else {
            (6..=15).contains(&digits.len())
        };
    if !digits_ok {
        return Err(AppError::Other("请输入正确手机号".into()));
    }
    Ok((digits.to_owned(), cc.to_owned()))
}

fn shared_oopz_device_id_with(
    state: &Mutex<AppState>,
    load_disk: impl FnOnce() -> Option<String>,
) -> AppResult<String> {
    let mut s = lock(state)?;
    if let Some(id) = s
        .oopz
        .as_ref()
        .map(|o| o.cred.device_id.clone())
        .filter(|d| !d.is_empty())
    {
        s.oopz_device_id = Some(id.clone());
        return Ok(id);
    }
    if let Some(id) = s.oopz_device_id.as_ref().filter(|d| !d.is_empty()) {
        return Ok(id.clone());
    }
    let id = load_disk()
        .filter(|d| !d.is_empty())
        .unwrap_or_else(crate::oopz::crypto::new_uuid_v4);
    s.oopz_device_id = Some(id.clone());
    Ok(id)
}

fn shared_oopz_device_id(state: &Mutex<AppState>) -> AppResult<String> {
    shared_oopz_device_id_with(state, || {
        crate::oopz::auth::load()
            .ok()
            .flatten()
            .map(|c| c.device_id)
    })
}

fn minimal_oopz_profile(uid: &str) -> crate::oopz::api::OopzProfile {
    crate::oopz::api::OopzProfile {
        uid: uid.to_owned(),
        pid: String::new(),
        name: "OOPZ 账号".into(),
        avatar: String::new(),
    }
}

async fn resolve_oopz_profile_with<F, Fut>(
    uid: &str,
    mut fetch_detail: F,
) -> AppResult<crate::oopz::api::OopzProfile>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = AppResult<crate::oopz::api::OopzProfile>>,
{
    match fetch_detail().await {
        Ok(profile) => Ok(profile),
        Err(AppError::Unauthorized(m)) => Err(AppError::Unauthorized(m)),
        Err(_) => match fetch_detail().await {
            Ok(profile) => Ok(profile),
            Err(AppError::Unauthorized(m)) => Err(AppError::Unauthorized(m)),
            Err(e) => {
                log::warn!("获取 OOPZ 用户信息失败，使用基础信息继续：{e}");
                Ok(minimal_oopz_profile(uid))
            }
        },
    }
}

async fn complete_oopz_login(
    state: &Mutex<AppState>,
    device_id: String,
    login: crate::oopz::api::OopzLoginResult,
) -> AppResult<crate::oopz::api::OopzProfile> {
    let cred = crate::oopz::auth::OopzCredential {
        uid: login.uid,
        signature: login.signature,
        device_id,
        signature_near_expired: login.signature_near_expired,
        api_host: crate::oopz::api::DEFAULT_HOST.to_owned(),
    };
    let authed = crate::oopz::api::OopzApi::with_auth(
        &cred.api_host,
        cred.uid.clone(),
        cred.signature.clone(),
        cred.device_id.clone(),
    )?;
    let profile = resolve_oopz_profile_with(&cred.uid, || authed.self_detail(&cred.uid)).await?;
    let mut s = lock(state)?;
    crate::oopz::auth::save(&cred)?;
    s.oopz_device_id = Some(cred.device_id.clone());
    s.oopz_gen = s.oopz_gen.wrapping_add(1);
    s.oopz = Some(crate::oopz::auth::OopzSession { cred });
    s.active_platform = Some(crate::platform::Platform::Oopz);
    Ok(profile)
}

static OOPZ_RESTORE_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

async fn oopz_restore_serialized<L, S, C, R, Fut>(
    restore_lock: &tokio::sync::Mutex<()>,
    state: &Mutex<AppState>,
    load_disk: L,
    save_disk: S,
    clear_disk: C,
    run_restore: R,
) -> AppResult<OopzRestore>
where
    L: Fn() -> AppResult<Option<crate::oopz::auth::OopzCredential>>,
    S: FnOnce(&crate::oopz::auth::OopzCredential) -> AppResult<()>,
    C: FnOnce() -> AppResult<()>,
    R: FnOnce(crate::oopz::auth::OopzCredential) -> Fut,
    Fut: Future<Output = crate::oopz::auth::RestoreOutcome>,
{
    let _guard = restore_lock.lock().await;
    oopz_restore_with(state, load_disk, save_disk, clear_disk, run_restore).await
}

async fn oopz_restore_with<L, S, C, R, Fut>(
    state: &Mutex<AppState>,
    load_disk: L,
    save_disk: S,
    clear_disk: C,
    run_restore: R,
) -> AppResult<OopzRestore>
where
    L: Fn() -> AppResult<Option<crate::oopz::auth::OopzCredential>>,
    S: FnOnce(&crate::oopz::auth::OopzCredential) -> AppResult<()>,
    C: FnOnce() -> AppResult<()>,
    R: FnOnce(crate::oopz::auth::OopzCredential) -> Fut,
    Fut: Future<Output = crate::oopz::auth::RestoreOutcome>,
{
    let Some(cred) = load_disk()? else {
        return Ok(OopzRestore::None);
    };
    let start_gen = lock(state)?.oopz_gen;
    let outcome = run_restore(cred.clone()).await;
    let mut s = lock(state)?;
    let disk = load_disk()?;
    let superseded = s.oopz_gen != start_gen
        || s.oopz.as_ref().is_some_and(|cur| cur.cred != cred)
        || disk.as_ref() != Some(&cred);
    if superseded {
        return Ok(OopzRestore::None);
    }
    if let Some(ref updated) = outcome.refreshed {
        save_disk(updated)?;
    }
    match outcome.result {
        Ok((updated, profile)) => {
            s.oopz_device_id = Some(updated.device_id.clone());
            s.oopz_gen = s.oopz_gen.wrapping_add(1);
            s.oopz = Some(crate::oopz::auth::OopzSession { cred: updated });
            if s.active_platform.is_none() {
                s.active_platform = Some(crate::platform::Platform::Oopz);
            }
            Ok(OopzRestore::Ready { me: profile })
        }
        Err(AppError::Unauthorized(message)) => {
            if s.oopz.is_none() {
                s.oopz_device_id = None;
                s.oopz_gen = s.oopz_gen.wrapping_add(1);
                clear_disk()?;
            }
            Ok(OopzRestore::Expired { message })
        }
        Err(e) => Err(e),
    }
}

#[tauri::command]
pub async fn oopz_restore_session(state: State<'_, Mutex<AppState>>) -> AppResult<OopzRestore> {
    let restore_lock = OOPZ_RESTORE_LOCK.get_or_init(|| tokio::sync::Mutex::new(()));
    oopz_restore_serialized(
        restore_lock,
        &state,
        crate::oopz::auth::load,
        crate::oopz::auth::save,
        crate::oopz::auth::clear,
        |cred| async move { crate::oopz::auth::restore(&cred).await },
    )
    .await
}

#[tauri::command]
pub async fn oopz_send_sms(
    phone: String,
    country_code: String,
    app: tauri::AppHandle,
    state: State<'_, Mutex<AppState>>,
    captcha: State<'_, crate::oopz::captcha::OopzCaptchaState>,
) -> AppResult<()> {
    let (phone, country_code) = validate_phone(&phone, &country_code)?;
    let ticket = crate::oopz::captcha::verify(&app, &captcha).await?;
    let device_id = shared_oopz_device_id(&state)?;
    let api = crate::oopz::api::OopzApi::new_anon(None, device_id)?;
    api.send_sms_code(&phone, &country_code, &ticket.ticket, &ticket.rand_str)
        .await
}

#[tauri::command]
pub async fn oopz_login_sms(
    phone: String,
    country_code: String,
    code: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<crate::oopz::api::OopzProfile> {
    let (phone, country_code) = validate_phone(&phone, &country_code)?;
    let code = code.trim();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(AppError::Other("请输入 6 位验证码".into()));
    }
    let device_id = shared_oopz_device_id(&state)?;
    let api = crate::oopz::api::OopzApi::new_anon(None, device_id.clone())?;
    let login = api.login_sms(&phone, &country_code, code).await?;
    complete_oopz_login(&state, device_id, login).await
}

#[tauri::command]
pub async fn oopz_login_password(
    phone: String,
    country_code: String,
    password: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<crate::oopz::api::OopzProfile> {
    let (phone, country_code) = validate_phone(&phone, &country_code)?;
    if password.is_empty() {
        return Err(AppError::Other("请输入密码".into()));
    }
    if password.len() > crate::oopz::crypto::MAX_PASSWORD_BYTES {
        return Err(AppError::Other(format!(
            "密码长度不能超过 {} 字节",
            crate::oopz::crypto::MAX_PASSWORD_BYTES
        )));
    }
    let device_id = shared_oopz_device_id(&state)?;
    let api = crate::oopz::api::OopzApi::new_anon(None, device_id.clone())?;
    let login = api.login_password(&phone, &country_code, &password).await?;
    complete_oopz_login(&state, device_id, login).await
}

#[tauri::command]
pub async fn set_active_platform(
    platform: crate::platform::Platform,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let mut s = lock(&state)?;
    let logged_in = match platform {
        crate::platform::Platform::Kook => s.token.is_some(),
        crate::platform::Platform::Oopz => s.oopz.is_some(),
    };
    if !logged_in {
        return Err(AppError::NotLoggedIn);
    }
    s.active_platform = Some(platform);
    Ok(())
}

#[tauri::command]
pub async fn oopz_logout(
    app: tauri::AppHandle,
    state: State<'_, Mutex<AppState>>,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    let (old, all_logged_out, cleared) = {
        let mut s = lock(&state)?;
        super::stop_oopz_gateway(&mut s);
        s.oopz_gen = s.oopz_gen.wrapping_add(1);
        s.oopz_device_id = None;
        s.oopz_cache.clear();
        let old = s.oopz.take();
        if s.active_platform == Some(crate::platform::Platform::Oopz) {
            s.active_platform = s.token.as_ref().map(|_| crate::platform::Platform::Kook);
        }
        (old, s.token.is_none(), crate::oopz::auth::clear())
    };
    let old_voice = {
        let mut slot = voice.0.lock().await;
        take_platform_voice_on_logout(&mut slot, crate::platform::Platform::Oopz, all_logged_out)
    };
    if let Some(v) = old_voice {
        tokio::join!(super::stop_share(&app), v.leave());
    }
    if let Some(session) = old
        && let Ok(api) = crate::oopz::api::OopzApi::with_auth(
            &session.cred.api_host,
            session.cred.uid,
            session.cred.signature,
            session.cred.device_id,
        )
    {
        let _ = api.exit().await;
    }
    cleared
}

#[cfg(test)]
async fn stop_test_if_logged_out(state: &Mutex<AppState>, voice: &VoiceState) -> AppResult<()> {
    let mut slot = voice.0.lock().await;
    let s = lock(state)?;
    if s.token.is_none() && s.oopz.is_none() {
        slot.stop_test();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::oopz::api::OopzProfile;
    use crate::oopz::auth::{OopzCredential, OopzSession, RestoreOutcome};

    #[test]
    fn phone_validation_checks_country_code_and_digits() {
        assert_eq!(
            validate_phone(" 13800138000 ", "+86").unwrap(),
            ("13800138000".into(), "+86".into())
        );
        assert!(validate_phone("23800138000", "+86").is_err());
        assert!(validate_phone("1380013800", "+86").is_err());
        assert!(validate_phone("1380013800a", "+86").is_err());
        assert_eq!(
            validate_phone("91234567", "+852").unwrap(),
            ("91234567".into(), "+852".into())
        );
        assert!(validate_phone("12345", "+852").is_err());
        assert!(validate_phone("91234567", "852").is_err());
    }

    #[test]
    fn shared_oopz_device_id_reuses_pending_id_and_resets() {
        let state = Mutex::new(AppState::default());
        let first = shared_oopz_device_id_with(&state, || None).unwrap();
        let second = shared_oopz_device_id_with(&state, || Some("other".into())).unwrap();
        assert_eq!(first, second);
        assert_eq!(
            state.lock().unwrap().oopz_device_id.as_deref(),
            Some(first.as_str())
        );

        state.lock().unwrap().oopz_device_id = None;
        let loaded = shared_oopz_device_id_with(&state, || Some("disk-id".into())).unwrap();
        assert_eq!(loaded, "disk-id");
    }

    #[tokio::test]
    async fn finish_qr_poll_validates_me_before_persisting_token() {
        let state = Mutex::new(AppState::default());
        let saved = Mutex::new(Vec::<String>::new());

        let unauth_calls = AtomicUsize::new(0);
        let err = finish_qr_poll_with(
            &state,
            QrStatus::Confirmed { me: None },
            Some("bad-tok".into()),
            |_| {
                unauth_calls.fetch_add(1, Ordering::SeqCst);
                async { Err(AppError::Unauthorized("无效".into())) }
            },
            |tok| {
                saved.lock().unwrap().push(tok.to_owned());
                Ok(())
            },
        )
        .await
        .unwrap_err();
        assert_eq!(unauth_calls.load(Ordering::SeqCst), 1);
        assert!(matches!(err, AppError::Unauthorized(_)));
        assert!(saved.lock().unwrap().is_empty());
        assert!(state.lock().unwrap().token.is_none());

        let transient_calls = AtomicUsize::new(0);
        let err_transient = finish_qr_poll_with(
            &state,
            QrStatus::Confirmed { me: None },
            Some("bad-transient".into()),
            |_| {
                transient_calls.fetch_add(1, Ordering::SeqCst);
                async {
                    Err(AppError::Api {
                        code: 500,
                        message: "down".into(),
                    })
                }
            },
            |tok| {
                saved.lock().unwrap().push(tok.to_owned());
                Ok(())
            },
        )
        .await
        .unwrap_err();
        assert_eq!(transient_calls.load(Ordering::SeqCst), 2);
        assert!(matches!(err_transient, AppError::Api { code: 500, .. }));
        assert!(saved.lock().unwrap().is_empty());
        assert!(state.lock().unwrap().token.is_none());

        let retry_ok_calls = AtomicUsize::new(0);
        let status = finish_qr_poll_with(
            &state,
            QrStatus::Confirmed { me: None },
            Some("good-tok".into()),
            |_| {
                let n = retry_ok_calls.fetch_add(1, Ordering::SeqCst);
                async move {
                    if n == 0 {
                        Err(AppError::Api {
                            code: 502,
                            message: "busy".into(),
                        })
                    } else {
                        Ok(serde_json::json!({ "id": "42", "username": "kook" }))
                    }
                }
            },
            |tok| {
                saved.lock().unwrap().push(tok.to_owned());
                Ok(())
            },
        )
        .await
        .unwrap();
        assert_eq!(retry_ok_calls.load(Ordering::SeqCst), 2);
        assert!(matches!(
            status,
            QrStatus::Confirmed { me: Some(ref m) } if m["id"] == "42"
        ));
        assert_eq!(saved.lock().unwrap().as_slice(), ["good-tok"]);
        assert_eq!(state.lock().unwrap().token.as_deref(), Some("good-tok"));
        assert_eq!(state.lock().unwrap().gate.me.as_deref(), Some("42"));
    }

    #[tokio::test]
    async fn resolve_oopz_profile_retries_transient_error_and_rejects_unauthorized() {
        let calls = AtomicUsize::new(0);
        let recovered = resolve_oopz_profile_with("u1", || {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            async move {
                if n == 0 {
                    Err(AppError::Api {
                        code: 500,
                        message: "busy".into(),
                    })
                } else {
                    Ok(OopzProfile {
                        uid: "u1".into(),
                        pid: "9".into(),
                        name: "oopzer".into(),
                        avatar: String::new(),
                    })
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(recovered.name, "oopzer");

        let calls_fallback = AtomicUsize::new(0);
        let fallback = resolve_oopz_profile_with("u2", || {
            calls_fallback.fetch_add(1, Ordering::SeqCst);
            async {
                Err(AppError::Api {
                    code: 502,
                    message: "down".into(),
                })
            }
        })
        .await
        .unwrap();
        assert_eq!(calls_fallback.load(Ordering::SeqCst), 2);
        assert_eq!(fallback.uid, "u2");
        assert_eq!(fallback.name, "OOPZ 账号");

        let calls_unauth = AtomicUsize::new(0);
        let err = resolve_oopz_profile_with("u3", || {
            calls_unauth.fetch_add(1, Ordering::SeqCst);
            async { Err(AppError::Unauthorized("凭据无效".into())) }
        })
        .await
        .unwrap_err();
        assert_eq!(calls_unauth.load(Ordering::SeqCst), 1);
        assert!(matches!(err, AppError::Unauthorized(_)));
    }

    #[tokio::test]
    async fn oopz_restore_persists_refreshed_cred_on_transient_failure_and_clears_unauthorized() {
        let cred = OopzCredential {
            uid: "u1".into(),
            signature: "old-sig".into(),
            device_id: "dev1".into(),
            ..Default::default()
        };
        let refreshed = OopzCredential {
            signature: "new-sig".into(),
            ..cred.clone()
        };
        let disk = Mutex::new(Some(cred.clone()));
        let state = Mutex::new(AppState::default());

        let err = oopz_restore_with(
            &state,
            || Ok(disk.lock().unwrap().clone()),
            |c| {
                *disk.lock().unwrap() = Some(c.clone());
                Ok(())
            },
            || {
                *disk.lock().unwrap() = None;
                Ok(())
            },
            |_| {
                let refreshed = refreshed.clone();
                async move {
                    RestoreOutcome {
                        refreshed: Some(refreshed),
                        result: Err(AppError::Api {
                            code: 502,
                            message: "transient".into(),
                        }),
                    }
                }
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(err, AppError::Api { code: 502, .. }));
        assert_eq!(
            disk.lock().unwrap().as_ref().map(|c| c.signature.as_str()),
            Some("new-sig")
        );
        assert!(state.lock().unwrap().oopz.is_none());

        let disk_unauth = Mutex::new(Some(cred));
        let expired = oopz_restore_with(
            &state,
            || Ok(disk_unauth.lock().unwrap().clone()),
            |_| Ok(()),
            || {
                *disk_unauth.lock().unwrap() = None;
                Ok(())
            },
            |_| async {
                RestoreOutcome {
                    refreshed: None,
                    result: Err(AppError::Unauthorized("账号已被禁用".into())),
                }
            },
        )
        .await
        .unwrap();
        assert!(matches!(
            expired,
            OopzRestore::Expired { ref message } if message == "账号已被禁用"
        ));
        assert!(disk_unauth.lock().unwrap().is_none());
    }

    #[tokio::test]
    async fn oopz_restore_ignores_superseded_result() {
        let cred = OopzCredential {
            uid: "u1".into(),
            signature: "old-sig".into(),
            device_id: "dev1".into(),
            ..Default::default()
        };
        let refreshed = OopzCredential {
            signature: "new-sig".into(),
            ..cred.clone()
        };
        let newer = OopzCredential {
            signature: "newer-login".into(),
            ..cred.clone()
        };
        let disk_sup = Mutex::new(Some(cred));
        let state_sup = Mutex::new(AppState::default());
        let sup_res = oopz_restore_with(
            &state_sup,
            || Ok(disk_sup.lock().unwrap().clone()),
            |c| {
                *disk_sup.lock().unwrap() = Some(c.clone());
                Ok(())
            },
            || Ok(()),
            |_| {
                let mut s = state_sup.lock().unwrap();
                s.oopz_gen = s.oopz_gen.wrapping_add(1);
                s.oopz = Some(OopzSession {
                    cred: newer.clone(),
                });
                *disk_sup.lock().unwrap() = Some(newer.clone());
                async {
                    RestoreOutcome {
                        refreshed: Some(refreshed),
                        result: Ok((
                            OopzCredential::default(),
                            OopzProfile {
                                uid: "stale".into(),
                                pid: String::new(),
                                name: "stale".into(),
                                avatar: String::new(),
                            },
                        )),
                    }
                }
            },
        )
        .await
        .unwrap();
        assert!(matches!(sup_res, OopzRestore::None));
        assert_eq!(
            disk_sup
                .lock()
                .unwrap()
                .as_ref()
                .map(|c| c.signature.as_str()),
            Some("newer-login")
        );
    }

    #[tokio::test]
    async fn stop_test_if_logged_out_only_stops_when_all_platforms_logged_out() {
        let voice = VoiceState::default();
        let state = Mutex::new(AppState::default());

        assert!(voice.0.lock().await.admit_test(Some(1)));
        let gen_with_kook = voice.0.lock().await.test_generation;
        state.lock().unwrap().token = Some("k".into());
        stop_test_if_logged_out(&state, &voice).await.unwrap();
        assert_eq!(voice.0.lock().await.test_generation, gen_with_kook);

        state.lock().unwrap().token = None;
        stop_test_if_logged_out(&state, &voice).await.unwrap();
        assert_ne!(voice.0.lock().await.test_generation, gen_with_kook);
    }

    #[tokio::test]
    async fn oopz_restore_serialized_serializes_concurrent_restores() {
        let restore_lock = tokio::sync::Mutex::new(());
        let initial = OopzCredential {
            uid: "u1".into(),
            signature: "sig-0".into(),
            device_id: "dev1".into(),
            ..Default::default()
        };
        let rotated = OopzCredential {
            signature: "sig-1".into(),
            ..initial.clone()
        };
        let disk = Mutex::new(Some(initial));
        let state = Mutex::new(AppState::default());
        let active = AtomicUsize::new(0);
        let max_active = AtomicUsize::new(0);
        let seen_sigs = Mutex::new(Vec::<String>::new());

        let run_one = || {
            oopz_restore_serialized(
                &restore_lock,
                &state,
                || Ok(disk.lock().unwrap().clone()),
                |c| {
                    *disk.lock().unwrap() = Some(c.clone());
                    Ok(())
                },
                || Ok(()),
                |cred| {
                    let rotated = rotated.clone();
                    let active = &active;
                    let max_active = &max_active;
                    let seen_sigs = &seen_sigs;
                    async move {
                        let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
                        max_active.fetch_max(cur, Ordering::SeqCst);
                        seen_sigs.lock().unwrap().push(cred.signature.clone());
                        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
                        active.fetch_sub(1, Ordering::SeqCst);
                        let next = if cred.signature == "sig-0" {
                            rotated
                        } else {
                            cred
                        };
                        RestoreOutcome {
                            refreshed: Some(next.clone()),
                            result: Ok((
                                next,
                                OopzProfile {
                                    uid: "u1".into(),
                                    pid: "9".into(),
                                    name: "oopzer".into(),
                                    avatar: String::new(),
                                },
                            )),
                        }
                    }
                },
            )
        };

        let (r1, r2) = tokio::join!(run_one(), run_one());
        assert!(matches!(r1.unwrap(), OopzRestore::Ready { .. }));
        assert!(matches!(r2.unwrap(), OopzRestore::Ready { .. }));
        assert_eq!(max_active.load(Ordering::SeqCst), 1);
        assert_eq!(seen_sigs.lock().unwrap().as_slice(), ["sig-0", "sig-1"]);
    }

    #[tokio::test]
    async fn kook_logout_preserves_active_oopz_voice_slot() {
        let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
        let session = crate::voice::VoiceSession::spawn(
            crate::platform::Platform::Oopz,
            "voice-1".into(),
            1,
            std::sync::Arc::new(|_| {}),
            crate::voice::MicPrefs::default(),
            |_ctl, _sink, _prefs| async move {
                let _ = done_rx.await;
            },
        );
        let mut slot = super::super::VoiceSlot::default();
        slot.talk.set(true);
        slot.volumes.insert("peer-1".into(), 50);
        slot.session = Some(session);

        let mut state = AppState {
            token: Some("kook-tok".into()),
            oopz: Some(OopzSession {
                cred: OopzCredential {
                    uid: "u1".into(),
                    signature: "sig".into(),
                    device_id: "dev".into(),
                    ..Default::default()
                },
            }),
            ..AppState::default()
        };
        super::super::reset(&mut state);
        let all_logged_out = state.oopz.is_none();
        assert!(!all_logged_out);

        let taken = take_platform_voice_on_logout(
            &mut slot,
            crate::platform::Platform::Kook,
            all_logged_out,
        );
        assert!(taken.is_none());
        assert!(slot.session.is_some());
        assert_eq!(
            slot.current_platform(),
            Some(crate::platform::Platform::Oopz)
        );
        assert!(slot.talk.open());
        assert_eq!(slot.volumes.get("peer-1").copied(), Some(50));

        let taken_oopz =
            take_platform_voice_on_logout(&mut slot, crate::platform::Platform::Oopz, true);
        assert!(taken_oopz.is_some());
        assert!(slot.session.is_none());
        assert!(slot.volumes.is_empty());
        let _ = done_tx.send(());
        taken_oopz.unwrap().leave().await;
    }
}
