use std::sync::Mutex;

use crate::error::{AppError, AppResult};
use crate::kook::api::Api;
use crate::kook::auth;

use super::AppState;

pub(crate) fn api_from(state: &Mutex<AppState>) -> AppResult<Api> {
    let token = state
        .lock()
        .map_err(|_| AppError::Other("状态锁损坏".into()))?
        .token
        .clone();
    let token = token.ok_or(AppError::NotLoggedIn)?;
    Api::new(Some(token))
}

pub(crate) fn lock(state: &Mutex<AppState>) -> AppResult<std::sync::MutexGuard<'_, AppState>> {
    state
        .lock()
        .map_err(|_| AppError::Other("状态锁损坏".into()))
}

pub(crate) fn sync_denoise_auth(s: &AppState) -> bool {
    let logged = s.token.is_some() || s.oopz.is_some();
    crate::audio::denoise::set_authorized(logged);
    logged
}

pub(crate) fn reset(s: &mut AppState) {
    if let Some(stop) = s.gateway_stop.take() {
        let _ = stop.send(true);
    }
    let oopz = s.oopz.take();
    let oopz_device_id = s.oopz_device_id.take();
    let oopz_gen = s.oopz_gen;
    let oopz_cache = std::mem::take(&mut s.oopz_cache);
    let oopz_gateway_stop = s.oopz_gateway_stop.take();
    let oopz_gateway_wake = s.oopz_gateway_wake.take();
    let oopz_gateway_gen = s.oopz_gateway_gen;
    let on_kook_expired = s.on_kook_expired.clone();
    let active_platform = oopz.as_ref().map(|_| crate::platform::Platform::Oopz);
    *s = AppState {
        gateway_gen: s.gateway_gen,
        oopz,
        oopz_device_id,
        oopz_gen,
        oopz_cache,
        oopz_gateway_stop,
        oopz_gateway_wake,
        oopz_gateway_gen,
        on_kook_expired,
        active_platform,
        ..AppState::default()
    };
    sync_denoise_auth(s);
    crate::kook::api::clear_guild_view_pool();
}

pub(crate) fn expire(state: &Mutex<AppState>, token: &str) -> bool {
    let on_expired = {
        let Ok(mut s) = state.lock() else {
            return false;
        };
        if token.is_empty() || s.token.as_deref() != Some(token) {
            return false;
        }
        let cb = s.on_kook_expired.clone();
        reset(&mut s);
        if let Err(e) = auth::clear_token() {
            log::warn!("清除凭据失败：{e}");
        }
        cb
    };
    if let Some(cb) = on_expired {
        cb();
    }
    true
}

pub(crate) async fn with_api_mutex<T, F, Fut>(state: &Mutex<AppState>, f: F) -> AppResult<T>
where
    F: FnOnce(Api) -> Fut,
    Fut: Future<Output = AppResult<T>>,
{
    let api = api_from(state)?;
    let token = api.token().unwrap_or_default().to_owned();
    let r = f(api).await;
    if matches!(r, Err(AppError::Unauthorized(_))) {
        expire(state, &token);
    }
    r
}

pub(crate) fn stop_oopz_gateway(s: &mut AppState) {
    if let Some(stop) = s.oopz_gateway_stop.take() {
        let _ = stop.send(true);
    }
    s.oopz_gateway_wake = None;
}

pub(crate) fn expire_oopz(state: &Mutex<AppState>, uid: &str, signature: &str) -> bool {
    let Ok(mut s) = state.lock() else {
        return false;
    };
    let matches = s
        .oopz
        .as_ref()
        .is_some_and(|o| o.cred.uid == uid && o.cred.signature == signature);
    if uid.is_empty() || signature.is_empty() || !matches {
        return false;
    }
    stop_oopz_gateway(&mut s);
    s.oopz = None;
    s.oopz_device_id = None;
    s.oopz_gen = s.oopz_gen.wrapping_add(1);
    s.oopz_cache.clear();
    if s.active_platform == Some(crate::platform::Platform::Oopz) {
        s.active_platform = s.token.as_ref().map(|_| crate::platform::Platform::Kook);
    }
    sync_denoise_auth(&s);
    if let Err(e) = crate::oopz::auth::clear() {
        log::warn!("清除凭据失败：{e}");
    }
    true
}

pub(crate) fn oopz_api_and_cache(
    state: &Mutex<AppState>,
) -> AppResult<(
    crate::oopz::api::OopzApi,
    crate::oopz::cache::OopzCache,
    crate::oopz::auth::OopzCredential,
)> {
    let s = lock(state)?;
    let cred = s.oopz.as_ref().ok_or(AppError::NotLoggedIn)?.cred.clone();
    let cache = s.oopz_cache.clone();
    drop(s);
    let api = crate::oopz::api::OopzApi::with_auth(
        &cred.api_host,
        cred.uid.clone(),
        cred.signature.clone(),
        cred.device_id.clone(),
    )?;
    Ok((api, cache, cred))
}

pub(crate) async fn with_oopz<T, F, Fut>(state: &Mutex<AppState>, f: F) -> AppResult<T>
where
    F: FnOnce(
        crate::oopz::api::OopzApi,
        crate::oopz::cache::OopzCache,
        crate::oopz::auth::OopzCredential,
    ) -> Fut,
    Fut: Future<Output = AppResult<T>>,
{
    let (api, cache, cred) = oopz_api_and_cache(state)?;
    let r = f(api, cache, cred.clone()).await;
    if matches!(r, Err(AppError::Unauthorized(_))) {
        expire_oopz(state, &cred.uid, &cred.signature);
    }
    r
}

pub(crate) async fn with_oopz_api<T, F, Fut>(state: &Mutex<AppState>, f: F) -> AppResult<T>
where
    F: FnOnce(crate::oopz::api::OopzApi) -> Fut,
    Fut: Future<Output = AppResult<T>>,
{
    with_oopz(state, move |api, _, _| f(api)).await
}

pub(crate) fn note(
    state: &Mutex<AppState>,
    token: &str,
    f: impl FnOnce(&mut crate::kook::gate::Gate),
) {
    if let Ok(mut s) = state.lock()
        && !token.is_empty()
        && s.token.as_deref() == Some(token)
    {
        f(&mut s.gate);
    }
}

pub(crate) fn token_of(state: &Mutex<AppState>) -> AppResult<String> {
    lock(state)?.token.clone().ok_or(AppError::NotLoggedIn)
}

pub(crate) fn check(
    state: &Mutex<AppState>,
    channel_id: &str,
    need: crate::kook::gate::Need,
) -> AppResult<()> {
    lock(state)?.gate.check(channel_id, need)
}

async fn ensure_basis(state: &Mutex<AppState>, api: &Api, channel_id: &str) -> AppResult<()> {
    use crate::kook::gate::Missing;
    let token = api.token().unwrap_or_default().to_owned();
    let missing = lock(state)?.gate.missing(channel_id);
    let guild = match missing {
        None => return Ok(()),
        Some(Missing::Access(g)) => g,
        Some(Missing::Channel) => {
            let g = api.channel_guild(channel_id).await?;
            let ticket = lock(state)?.gate.ticket();
            let list = api.channels(&g).await?;
            note(state, &token, |gate| gate.set_channels(&g, &list, ticket));
            if lock(state)?.gate.missing(channel_id) != Some(Missing::Access(g.clone())) {
                return Ok(());
            }
            g
        }
    };
    log::info!("加入前补取服务器权限依据");
    let ticket = lock(state)?.gate.ticket();
    let access = api.guild_access(&guild).await?;
    note(state, &token, |gate| {
        gate.set_access(&guild, access, ticket);
    });
    Ok(())
}

pub(crate) async fn check_loaded(
    state: &Mutex<AppState>,
    api: &Api,
    channel_id: &str,
    need: crate::kook::gate::Need,
) -> AppResult<()> {
    if let Err(e) = ensure_basis(state, api, channel_id).await {
        log::warn!("补取频道权限依据失败：{e}");
    }
    check(state, channel_id, need)
}
