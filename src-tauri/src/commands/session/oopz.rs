use std::sync::{Mutex, OnceLock};

use serde::Serialize;

use super::super::{AppState, VoiceState, lock, stop_oopz_gateway, stop_share, sync_denoise_auth};
use super::kook::take_platform_voice_on_logout;
use crate::error::{AppError, AppResult};
use crate::oopz::api::{DEFAULT_HOST, OopzApi, OopzLoginResult, OopzProfile};
use crate::oopz::auth::{OopzCredential, OopzSession, RestoreOutcome};
use crate::oopz::captcha::OopzCaptchaState;
use crate::platform::Platform;

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum OopzRestore {
    None,
    Ready { me: OopzProfile },
    Expired { message: String },
}

pub(super) fn validate_phone(phone: &str, country_code: &str) -> AppResult<(String, String)> {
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

pub(super) fn shared_oopz_device_id_with(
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

fn minimal_oopz_profile(uid: &str) -> OopzProfile {
    OopzProfile {
        uid: uid.to_owned(),
        pid: String::new(),
        name: "OOPZ 账号".into(),
        avatar: String::new(),
    }
}

pub(super) async fn resolve_oopz_profile_with<F, Fut>(
    uid: &str,
    mut fetch_detail: F,
) -> AppResult<OopzProfile>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = AppResult<OopzProfile>>,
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
    login: OopzLoginResult,
) -> AppResult<OopzProfile> {
    let cred = OopzCredential {
        uid: login.uid,
        signature: login.signature,
        device_id,
        signature_near_expired: login.signature_near_expired,
        api_host: DEFAULT_HOST.to_owned(),
    };
    let authed = OopzApi::with_auth(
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
    s.oopz = Some(OopzSession { cred });
    s.active_platform = Some(Platform::Oopz);
    sync_denoise_auth(&s);
    Ok(profile)
}

static OOPZ_RESTORE_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

pub(super) async fn oopz_restore_serialized<L, S, C, R, Fut>(
    restore_lock: &tokio::sync::Mutex<()>,
    state: &Mutex<AppState>,
    load_disk: L,
    save_disk: S,
    clear_disk: C,
    run_restore: R,
) -> AppResult<OopzRestore>
where
    L: Fn() -> AppResult<Option<OopzCredential>>,
    S: FnOnce(&OopzCredential) -> AppResult<()>,
    C: FnOnce() -> AppResult<()>,
    R: FnOnce(OopzCredential) -> Fut,
    Fut: Future<Output = RestoreOutcome>,
{
    let _guard = restore_lock.lock().await;
    oopz_restore_with(state, load_disk, save_disk, clear_disk, run_restore).await
}

pub(super) async fn oopz_restore_with<L, S, C, R, Fut>(
    state: &Mutex<AppState>,
    load_disk: L,
    save_disk: S,
    clear_disk: C,
    run_restore: R,
) -> AppResult<OopzRestore>
where
    L: Fn() -> AppResult<Option<OopzCredential>>,
    S: FnOnce(&OopzCredential) -> AppResult<()>,
    C: FnOnce() -> AppResult<()>,
    R: FnOnce(OopzCredential) -> Fut,
    Fut: Future<Output = RestoreOutcome>,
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
            s.oopz = Some(OopzSession { cred: updated });
            if s.active_platform.is_none() {
                s.active_platform = Some(Platform::Oopz);
            }
            sync_denoise_auth(&s);
            Ok(OopzRestore::Ready { me: profile })
        }
        Err(AppError::Unauthorized(message)) => {
            if s.oopz.is_none() {
                s.oopz_device_id = None;
                s.oopz_gen = s.oopz_gen.wrapping_add(1);
                sync_denoise_auth(&s);
                clear_disk()?;
            }
            Ok(OopzRestore::Expired { message })
        }
        Err(e) => Err(e),
    }
}

pub(super) async fn restore_session(state: &Mutex<AppState>) -> AppResult<OopzRestore> {
    let restore_lock = OOPZ_RESTORE_LOCK.get_or_init(|| tokio::sync::Mutex::new(()));
    oopz_restore_serialized(
        restore_lock,
        state,
        crate::oopz::auth::load,
        crate::oopz::auth::save,
        crate::oopz::auth::clear,
        |cred| async move { crate::oopz::auth::restore(&cred).await },
    )
    .await
}

pub(super) async fn send_sms(
    phone: String,
    country_code: String,
    app: &tauri::AppHandle,
    state: &Mutex<AppState>,
    captcha: &OopzCaptchaState,
) -> AppResult<()> {
    let (phone, country_code) = validate_phone(&phone, &country_code)?;
    let ticket = crate::oopz::captcha::verify(app, captcha).await?;
    let device_id = shared_oopz_device_id(state)?;
    let api = OopzApi::new_anon(None, device_id)?;
    api.send_sms_code(&phone, &country_code, &ticket.ticket, &ticket.rand_str)
        .await
}

pub(super) async fn login_sms(
    phone: String,
    country_code: String,
    code: String,
    state: &Mutex<AppState>,
) -> AppResult<OopzProfile> {
    let (phone, country_code) = validate_phone(&phone, &country_code)?;
    let code = code.trim();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(AppError::Other("请输入 6 位验证码".into()));
    }
    let device_id = shared_oopz_device_id(state)?;
    let api = OopzApi::new_anon(None, device_id.clone())?;
    let login = api.login_sms(&phone, &country_code, code).await?;
    complete_oopz_login(state, device_id, login).await
}

pub(super) async fn login_password(
    phone: String,
    country_code: String,
    password: String,
    state: &Mutex<AppState>,
) -> AppResult<OopzProfile> {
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
    let device_id = shared_oopz_device_id(state)?;
    let api = OopzApi::new_anon(None, device_id.clone())?;
    let login = api.login_password(&phone, &country_code, &password).await?;
    complete_oopz_login(state, device_id, login).await
}

pub(super) fn set_active_platform(platform: Platform, state: &Mutex<AppState>) -> AppResult<()> {
    let mut s = lock(state)?;
    let logged_in = match platform {
        Platform::Kook => s.token.is_some(),
        Platform::Oopz => s.oopz.is_some(),
    };
    if !logged_in {
        return Err(AppError::NotLoggedIn);
    }
    s.active_platform = Some(platform);
    Ok(())
}

pub(super) async fn logout(
    app: tauri::AppHandle,
    state: &Mutex<AppState>,
    voice: &VoiceState,
) -> AppResult<()> {
    crate::activity::clear_platform(&app, Platform::Oopz).await;
    let (old, all_logged_out, cleared) = {
        let mut s = lock(state)?;
        stop_oopz_gateway(&mut s);
        s.oopz_gen = s.oopz_gen.wrapping_add(1);
        s.oopz_device_id = None;
        s.oopz_cache.clear();
        let old = s.oopz.take();
        if s.active_platform == Some(Platform::Oopz) {
            s.active_platform = s.token.as_ref().map(|_| Platform::Kook);
        }
        sync_denoise_auth(&s);
        (old, s.token.is_none(), crate::oopz::auth::clear())
    };
    crate::activity::wake(&app);
    let old_voice = {
        let mut slot = voice.0.lock().await;
        take_platform_voice_on_logout(&mut slot, Platform::Oopz, all_logged_out)
    };
    if let Some(v) = old_voice {
        tokio::join!(stop_share(&app), v.leave());
    }
    if let Some(session) = old
        && let Ok(api) = OopzApi::with_auth(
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
