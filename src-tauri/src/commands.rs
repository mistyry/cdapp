use std::sync::Mutex;

use tauri::{AppHandle, State};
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
    pub(crate) fn active_platform(&self) -> crate::platform::Platform {
        self.session
            .as_ref()
            .filter(|s| !s.is_finished())
            .map_or(crate::platform::Platform::default(), |s| s.platform)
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

fn api(state: &State<'_, Mutex<AppState>>) -> AppResult<Api> {
    api_from(state.inner())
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
    *s = AppState {
        gateway_gen: s.gateway_gen,
        oopz,
        oopz_device_id,
        oopz_gen,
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

async fn with_api<T, F, Fut>(state: &State<'_, Mutex<AppState>>, f: F) -> AppResult<T>
where
    F: FnOnce(Api) -> Fut,
    Fut: Future<Output = AppResult<T>>,
{
    with_api_mutex(state.inner(), f).await
}

fn note(state: &Mutex<AppState>, token: &str, f: impl FnOnce(&mut crate::kook::gate::Gate)) {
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

fn check(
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

fn stop_voice(app: &AppHandle) {
    use tauri::Manager;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let old = {
            let state = app.state::<VoiceState>();
            let mut slot = state.0.lock().await;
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
    use super::{AppState, VoiceSlot, reset};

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
}
