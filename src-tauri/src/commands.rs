use std::sync::Mutex;

use tauri::AppHandle;
use tokio::sync::watch;

use crate::error::{AppError, AppResult};
use crate::kook::api::Api;
use crate::kook::auth;
use crate::voice::VoiceSession;

mod dm;
mod gateway;
mod guild;
#[cfg(desktop)]
mod hotkey;
mod message;
mod moderation;
mod session;
mod share;
mod sound;
mod storage;
mod upload;
mod voice;

pub use dm::*;
pub use gateway::*;
pub use guild::*;
#[cfg(desktop)]
pub use hotkey::*;
pub use message::*;
pub use moderation::*;
pub use session::*;
pub use share::*;
pub use sound::*;
pub use storage::*;
pub use upload::*;
pub use voice::*;

#[derive(Default)]
pub struct AppState {
    pub token: Option<String>,
    pub session_id: Option<String>,
    pub gateway_stop: Option<watch::Sender<bool>>,
    pub gateway_wake: Option<std::sync::Arc<tokio::sync::Notify>>,
    pub gateway_gen: u64,
    pub uploads: std::collections::HashMap<String, std::sync::Arc<tokio::sync::Notify>>,
    pub gate: crate::kook::gate::Gate,
    pub oopz: Option<crate::oopz::auth::OopzSession>,
    pub oopz_device_id: Option<String>,
    pub oopz_gen: u64,
    pub oopz_cache: crate::oopz::cache::OopzCache,
    pub oopz_gateway_stop: Option<watch::Sender<bool>>,
    pub oopz_gateway_wake: Option<std::sync::Arc<tokio::sync::Notify>>,
    pub oopz_gateway_gen: u64,
    pub active_platform: Option<crate::platform::Platform>,
}

#[derive(Default)]
pub struct VoiceSlot {
    pub session: Option<VoiceSession>,
    pub generation: u64,
    pub latest: u64,
    pub input: Option<String>,
    pub output: Option<String>,
    pub gain: crate::audio::dsp::Gain,
    pub denoise: crate::audio::denoise::Denoise,
    pub denoise_seq: u64,
    pub volumes: std::collections::HashMap<String, u16>,
    pub denoised: std::collections::HashSet<String>,
    pub master: Option<u16>,
    pub effect_volume: u16,
    pub effects_off: Vec<u8>,
    pub muted: bool,
    pub deafened: bool,
    pub push_to_talk: bool,
    pub talk: crate::audio::capture::Talk,
    pub test: Option<crate::audio::loopback::Loopback>,
    pub test_request: u64,
    pub test_generation: u64,
}

impl VoiceSlot {
    #[must_use]
    pub fn from_prefs(p: &crate::audio::store::AudioPrefs) -> Self {
        let slot = Self {
            input: p.input.clone(),
            output: p.output.clone(),
            master: Some(p.master),
            effect_volume: p.effect_volume,
            effects_off: p.effects_off.clone(),
            muted: p.muted,
            deafened: p.deafened,
            push_to_talk: p.push_to_talk,
            ..Self::default()
        };
        slot.talk.set(!p.push_to_talk);
        slot.gain.set(p.gain);
        slot.denoise.set(p.denoise);
        slot.denoise.set_mode(p.denoise_mode);
        slot
    }

    #[must_use]
    pub fn prefs(&self) -> crate::audio::store::AudioPrefs {
        crate::audio::store::AudioPrefs {
            input: self.input.clone(),
            output: self.output.clone(),
            gain: self.gain.percent(),
            master: self.master.unwrap_or(100),
            effect_volume: self.effect_volume,
            effects_off: self.effects_off.clone(),
            muted: self.muted,
            deafened: self.deafened,
            denoise: self.denoise.on(),
            denoise_mode: self.denoise.mode(),
            push_to_talk: self.push_to_talk,
        }
    }

    pub fn persist(&self) {
        crate::audio::store::save_later(self.prefs());
    }
}

impl VoiceSlot {
    #[must_use]
    pub(crate) fn current_platform(&self) -> Option<crate::platform::Platform> {
        self.session
            .as_ref()
            .filter(|s| !s.is_finished())
            .map(|s| s.platform)
    }

    #[must_use]
    pub(crate) fn active_platform(&self) -> crate::platform::Platform {
        self.current_platform().unwrap_or_default()
    }

    pub fn admit_join(&mut self, request: u64) -> bool {
        if request <= self.latest {
            return false;
        }
        self.latest = request;
        true
    }

    pub fn reset_account(&mut self) {
        self.stop_test();
        self.volumes.clear();
        self.denoised.clear();
    }

    pub fn admit_test(&mut self, request: Option<u64>) -> bool {
        if let Some(request) = request {
            if request <= self.test_request {
                return false;
            }
            self.test_request = request;
        }
        self.test_generation = self.test_generation.wrapping_add(1);
        true
    }

    pub fn stop_test(&mut self) {
        self.test_generation = self.test_generation.wrapping_add(1);
        if let Some(test) = self.test.take() {
            test.stop();
            tauri::async_runtime::spawn_blocking(move || drop(test));
        }
    }

    pub fn note_leave(&mut self, request: Option<u64>) {
        if let Some(r) = request {
            self.latest = self.latest.max(r);
        }
    }
}

#[derive(Default)]
pub struct VoiceState(pub tokio::sync::Mutex<VoiceSlot>);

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

fn reset(s: &mut AppState) {
    if let Some(stop) = s.gateway_stop.take() {
        let _ = stop.send(true);
    }
    crate::audio::denoise::set_license(None);
    let oopz = s.oopz.take();
    let oopz_device_id = s.oopz_device_id.take();
    let oopz_gen = s.oopz_gen;
    let oopz_cache = std::mem::take(&mut s.oopz_cache);
    let oopz_gateway_stop = s.oopz_gateway_stop.take();
    let oopz_gateway_wake = s.oopz_gateway_wake.take();
    let oopz_gateway_gen = s.oopz_gateway_gen;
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
        active_platform,
        ..AppState::default()
    };
}

pub(crate) fn expire(state: &Mutex<AppState>, token: &str) -> bool {
    let Ok(mut s) = state.lock() else {
        return false;
    };
    if token.is_empty() || s.token.as_deref() != Some(token) {
        return false;
    }
    reset(&mut s);
    if let Err(e) = auth::clear_token() {
        log::warn!("清除凭据失败：{e}");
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

fn select_logged_in(
    s: &AppState,
    explicit: Option<crate::platform::Platform>,
    hint: Option<crate::platform::Platform>,
) -> AppResult<crate::platform::Platform> {
    if let Some(p) = explicit {
        return Ok(p);
    }
    match (s.token.is_some(), s.oopz.is_some()) {
        (true, false) => Ok(crate::platform::Platform::Kook),
        (false, true) => Ok(crate::platform::Platform::Oopz),
        (false, false) => Err(AppError::NotLoggedIn),
        (true, true) => Ok(hint
            .or(s.active_platform)
            .unwrap_or(crate::platform::Platform::Kook)),
    }
}

pub(crate) fn resolve_platform(
    state: &Mutex<AppState>,
    explicit: Option<crate::platform::Platform>,
) -> AppResult<crate::platform::Platform> {
    let s = lock(state)?;
    select_logged_in(&s, explicit, None)
}

pub(crate) fn resolve_platform_for_guild(
    state: &Mutex<AppState>,
    guild_id: &str,
    explicit: Option<crate::platform::Platform>,
) -> AppResult<crate::platform::Platform> {
    let s = lock(state)?;
    let is_oopz_guild = !guild_id.is_empty()
        && (s.oopz_cache.areas().iter().any(|a| a == guild_id)
            || (guild_id.bytes().all(|b| b.is_ascii_alphanumeric())
                && !guild_id.bytes().all(|b| b.is_ascii_digit())));
    let hint = is_oopz_guild.then_some(crate::platform::Platform::Oopz);
    select_logged_in(&s, explicit, hint)
}

pub(crate) fn resolve_platform_for_channel(
    state: &Mutex<AppState>,
    channel_id: &str,
    explicit: Option<crate::platform::Platform>,
) -> AppResult<crate::platform::Platform> {
    let s = lock(state)?;
    let hint = if !channel_id.is_empty() && s.oopz_cache.area_of_channel(channel_id).is_some() {
        Some(crate::platform::Platform::Oopz)
    } else if !channel_id.is_empty() && s.gate.guild_of(channel_id).is_some() {
        Some(crate::platform::Platform::Kook)
    } else if !channel_id.is_empty()
        && channel_id.bytes().all(|b| b.is_ascii_alphanumeric())
        && !channel_id.bytes().all(|b| b.is_ascii_digit())
    {
        Some(crate::platform::Platform::Oopz)
    } else {
        None
    };
    select_logged_in(&s, explicit, hint)
}

pub(crate) fn resolve_platform_for_message(
    state: &Mutex<AppState>,
    msg_id: &str,
    ctx: &crate::platform::MessageContext,
    explicit: Option<crate::platform::Platform>,
) -> AppResult<crate::platform::Platform> {
    let s = lock(state)?;
    let hint = if s.oopz_cache.message_meta(msg_id).is_some()
        || ctx.raw_timestamp.is_some()
        || ctx
            .channel_id
            .as_deref()
            .is_some_and(|c| s.oopz_cache.area_of_channel(c).is_some())
        || ctx
            .guild_id
            .as_deref()
            .is_some_and(|g| s.oopz_cache.areas().iter().any(|a| a == g))
    {
        Some(crate::platform::Platform::Oopz)
    } else {
        None
    };
    select_logged_in(&s, explicit, hint)
}

pub(crate) fn resolve_platform_for_dm(
    state: &Mutex<AppState>,
    chat_code: Option<&str>,
    msg_id: Option<&str>,
    user_id: Option<&str>,
    explicit: Option<crate::platform::Platform>,
) -> AppResult<crate::platform::Platform> {
    let s = lock(state)?;
    let hint = if chat_code.is_some_and(|c| s.oopz_cache.owns_dm(c))
        || msg_id.is_some_and(|m| s.oopz_cache.message_meta(m).is_some_and(|x| x.is_dm))
        || user_id.is_some_and(|u| s.oopz_cache.person(u).is_some())
        || chat_code.is_some_and(|c| {
            c.bytes().all(|b| b.is_ascii_alphanumeric()) && !c.bytes().all(|b| b.is_ascii_digit())
        }) {
        Some(crate::platform::Platform::Oopz)
    } else {
        None
    };
    select_logged_in(&s, explicit, hint)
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

#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum GatewayStatus {
    Ready {
        platform: crate::platform::Platform,
        kind: crate::platform::ReadyKind,
    },
    Disconnected {
        platform: crate::platform::Platform,
        reason: String,
        retry_in_ms: u64,
    },
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SessionExpired {
    pub platform: crate::platform::Platform,
    pub message: String,
}

pub(crate) fn emit_session_expired(
    app: &AppHandle,
    platform: crate::platform::Platform,
    message: String,
) -> tauri::Result<()> {
    use tauri::Emitter;
    app.emit("session://expired", SessionExpired { platform, message })
}

pub(crate) fn check(
    state: &Mutex<AppState>,
    channel_id: &str,
    need: crate::kook::gate::Need,
) -> AppResult<()> {
    lock(state)?.gate.check(channel_id, need)
}

fn wake_voice_slot(slot: &VoiceSlot, platform: crate::platform::Platform) {
    if let Some(s) = slot.session.as_ref()
        && s.platform == platform
    {
        s.control().wake();
    }
}

pub(crate) fn wake_voice(app: &AppHandle, platform: crate::platform::Platform) {
    use tauri::Manager;
    if let Ok(slot) = app.state::<VoiceState>().0.try_lock() {
        wake_voice_slot(&slot, platform);
    }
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

pub(crate) fn stop_voice_for(app: &AppHandle, platform: Option<crate::platform::Platform>) {
    use tauri::Manager;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let old = {
            let state = app.state::<VoiceState>();
            let mut slot = state.0.lock().await;
            let matched =
                platform.is_none_or(|p| slot.session.as_ref().is_some_and(|s| s.platform == p));
            if !matched {
                return;
            }
            slot.talk.set(false);
            slot.stop_test();
            slot.session.take()
        };
        tokio::join!(stop_share(&app), async {
            if let Some(v) = old {
                v.leave().await;
            }
        });
    });
}

pub(crate) async fn stop_share(app: &AppHandle) {
    #[cfg(windows)]
    {
        use tauri::Manager;
        let old = app.state::<WatchState>().0.lock().await.session.take();
        if let Some(w) = old {
            w.stop().await;
        }
        let old = app.state::<ShareState>().0.lock().await.session.take();
        if let Some(s) = old {
            s.stop().await;
        }
    }
    #[cfg(not(windows))]
    let _ = app;
}

#[cfg(test)]
mod tests {
    use super::{
        AppError, AppState, Mutex, VoiceSlot, reset, resolve_platform,
        resolve_platform_for_channel, resolve_platform_for_dm, resolve_platform_for_guild,
        resolve_platform_for_message,
    };

    #[test]
    fn push_to_talk_starts_with_closed_gate_and_round_trips() {
        let p = crate::audio::store::AudioPrefs {
            push_to_talk: true,
            ..Default::default()
        };
        let slot = VoiceSlot::from_prefs(&p);
        assert!(slot.push_to_talk);
        assert!(!slot.talk.open());
        assert!(slot.prefs().push_to_talk);
        let slot = VoiceSlot::from_prefs(&crate::audio::store::AudioPrefs::default());
        assert!(slot.talk.open());
    }

    pub(super) static LICENSE_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn reset_stops_gateway_and_clears_token_preserving_oopz() {
        let _g = LICENSE_SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::audio::denoise::set_license(Some("cert".into()));
        let (tx, rx) = tokio::sync::watch::channel(false);
        let mut s = AppState {
            token: Some("t".into()),
            session_id: Some("s".into()),
            gateway_stop: Some(tx),
            gateway_gen: 7,
            oopz: Some(crate::oopz::auth::OopzSession {
                cred: crate::oopz::auth::OopzCredential {
                    uid: "u".into(),
                    signature: "sig".into(),
                    device_id: "dev".into(),
                    ..Default::default()
                },
            }),
            oopz_device_id: Some("dev".into()),
            oopz_gen: 3,
            ..AppState::default()
        };
        reset(&mut s);
        assert!(*rx.borrow());
        assert!(s.token.is_none());
        assert!(s.session_id.is_none());
        assert!(s.gateway_stop.is_none());
        assert_eq!(s.gateway_gen, 7);
        assert_eq!(s.oopz.as_ref().map(|o| o.cred.uid.as_str()), Some("u"));
        assert_eq!(s.oopz_device_id.as_deref(), Some("dev"));
        assert_eq!(s.oopz_gen, 3);
        assert!(!crate::audio::denoise::has_license());
    }

    #[test]
    fn logout_resets_account_volumes() {
        let mut slot = VoiceSlot::default();
        slot.volumes.insert("u1".into(), 0);
        slot.master = Some(30);
        slot.output = Some("dev".into());
        slot.reset_account();
        assert!(slot.volumes.is_empty());
        assert_eq!(slot.master, Some(30));
        assert_eq!(slot.output.as_deref(), Some("dev"));
    }

    #[test]
    fn stale_voice_join_is_rejected_after_newer_leave_or_join() {
        let mut slot = VoiceSlot::default();
        slot.note_leave(Some(2));
        assert!(!slot.admit_join(1));
        assert!(slot.admit_join(4));
        assert!(!slot.admit_join(3));
        slot.note_leave(None);
        assert!(slot.admit_join(5));
    }
    #[test]
    fn mic_test_stop_and_reset_invalidate_pending_starts() {
        let mut slot = VoiceSlot::default();
        assert!(slot.admit_test(Some(11)));
        let pending = slot.test_generation;
        assert!(slot.admit_test(Some(12)));
        slot.stop_test();
        assert_ne!(slot.test_generation, pending);
        assert!(!slot.admit_test(Some(11)));
        assert!(slot.admit_test(Some(13)));
        let pending = slot.test_generation;
        slot.reset_account();
        assert_ne!(slot.test_generation, pending);
    }

    #[tokio::test]
    async fn active_platform_tracks_live_session() {
        let mut slot = VoiceSlot::default();
        assert_eq!(slot.active_platform(), crate::platform::Platform::Kook);
        let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
        let session = crate::voice::VoiceSession::spawn(
            crate::platform::Platform::Oopz,
            "c".into(),
            1,
            std::sync::Arc::new(|_| {}),
            crate::voice::MicPrefs::default(),
            |_ctl, _sink, _prefs| async move {
                let _ = done_rx.await;
            },
        );
        let ended = session.ended();
        slot.session = Some(session);
        assert_eq!(slot.active_platform(), crate::platform::Platform::Oopz);
        done_tx.send(()).unwrap();
        ended.wait().await;
        tokio::time::timeout(std::time::Duration::from_secs(1), async {
            while slot.session.as_ref().is_some_and(|s| !s.is_finished()) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(slot.active_platform(), crate::platform::Platform::Kook);
    }

    #[test]
    fn resolve_platform_routes_single_and_dual_accounts_by_context() {
        use crate::oopz::auth::{OopzCredential, OopzSession};
        use crate::oopz::cache::CachedMessage;
        use crate::platform::{MessageContext, Platform};

        let s = Mutex::new(AppState::default());
        assert!(matches!(
            resolve_platform(&s, None),
            Err(AppError::NotLoggedIn)
        ));

        {
            let mut g = s.lock().unwrap();
            g.oopz = Some(OopzSession {
                cred: OopzCredential {
                    uid: "u1".into(),
                    signature: "sig".into(),
                    device_id: "dev".into(),
                    ..Default::default()
                },
            });
        }
        assert_eq!(resolve_platform(&s, None).unwrap(), Platform::Oopz);

        {
            let mut g = s.lock().unwrap();
            g.token = Some("t1".into());
            g.active_platform = Some(Platform::Kook);
            g.oopz_cache.set_areas(vec!["01AREA".into()]);
            g.oopz_cache.record_channels(
                "01AREA",
                &[crate::platform::Channel {
                    id: "01CHAN".into(),
                    name: "text".into(),
                    kind: crate::platform::ChannelKind::Text,
                    raw_type: 1,
                    parent_id: None,
                    level: 0,
                    limit: 0,
                    overwrites: Vec::new(),
                    user_overwrites: Vec::new(),
                    has_password: false,
                    permission_sync: false,
                    users: Vec::new(),
                    preview: String::new(),
                    secret: false,
                    home: false,
                    temp: false,
                    raw_kind: String::new(),
                }],
            );
            g.oopz_cache.remember_message(
                "m1",
                CachedMessage {
                    area_id: "01AREA".into(),
                    channel_id: "01CHAN".into(),
                    raw_timestamp: "1700000000000000".into(),
                    person: "u1".into(),
                    is_dm: false,
                    target_uid: String::new(),
                },
            );
            g.oopz_cache.remember_dm_target("dm01", "peer1");
        }
        assert_eq!(resolve_platform(&s, None).unwrap(), Platform::Kook);
        assert_eq!(
            resolve_platform(&s, Some(Platform::Oopz)).unwrap(),
            Platform::Oopz
        );
        assert_eq!(
            resolve_platform_for_guild(&s, "01AREA", None).unwrap(),
            Platform::Oopz
        );
        assert_eq!(
            resolve_platform_for_guild(&s, "123456", None).unwrap(),
            Platform::Kook
        );
        assert_eq!(
            resolve_platform_for_channel(&s, "01CHAN", None).unwrap(),
            Platform::Oopz
        );
        assert_eq!(
            resolve_platform_for_message(&s, "m1", &MessageContext::default(), None).unwrap(),
            Platform::Oopz
        );
        assert_eq!(
            resolve_platform_for_dm(&s, Some("dm01"), None, None, None).unwrap(),
            Platform::Oopz
        );
    }

    #[test]
    fn gateway_status_and_session_expired_serialize_platform() {
        let ready = serde_json::to_value(super::GatewayStatus::Ready {
            platform: crate::platform::Platform::Oopz,
            kind: crate::platform::ReadyKind::New,
        })
        .unwrap();
        assert_eq!(ready["state"], "ready");
        assert_eq!(ready["platform"], "oopz");
        assert_eq!(ready["kind"], "new");

        let disc = serde_json::to_value(super::GatewayStatus::Disconnected {
            platform: crate::platform::Platform::Kook,
            reason: "lost".into(),
            retry_in_ms: 1000,
        })
        .unwrap();
        assert_eq!(disc["state"], "disconnected");
        assert_eq!(disc["platform"], "kook");
        assert_eq!(disc["retry_in_ms"], 1000);

        let exp = serde_json::to_value(super::SessionExpired {
            platform: crate::platform::Platform::Oopz,
            message: "expired".into(),
        })
        .unwrap();
        assert_eq!(exp["platform"], "oopz");
        assert_eq!(exp["message"], "expired");
    }

    #[tokio::test]
    async fn wake_voice_slot_only_wakes_matching_platform() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
        let session = crate::voice::VoiceSession::spawn(
            crate::platform::Platform::Kook,
            "c1".into(),
            1,
            std::sync::Arc::new(|_| {}),
            crate::voice::MicPrefs::default(),
            move |mut ctl, _sink, _prefs| async move {
                let mut done_rx = done_rx;
                loop {
                    tokio::select! {
                        _ = &mut done_rx => break,
                        item = ctl.recv() => {
                            let Some(item) = item else { break };
                            let _ = tx.send(item);
                        }
                    }
                }
            },
        );
        let slot = VoiceSlot {
            session: Some(session),
            ..VoiceSlot::default()
        };

        super::wake_voice_slot(&slot, crate::platform::Platform::Oopz);
        tokio::task::yield_now().await;
        assert!(rx.try_recv().is_err());

        super::wake_voice_slot(&slot, crate::platform::Platform::Kook);
        let msg = tokio::time::timeout(std::time::Duration::from_secs(1), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(msg, crate::voice::Ctl::Wake));

        let _ = done_tx.send(());
        if let Some(s) = slot.session {
            s.leave().await;
        }
    }
}
