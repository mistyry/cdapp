#[cfg(test)]
use std::sync::Mutex;

use tauri::AppHandle;
use tokio::sync::watch;

#[cfg(test)]
use crate::error::AppError;
use crate::voice::VoiceSession;

mod account;
mod activity;
mod dm;
mod gateway;
mod guild;
#[cfg(desktop)]
mod hotkey;
mod kook_channel;
mod message;
mod moderation;
mod oopz_channel;
mod routing;
mod session;
mod share;
mod sound;
mod storage;
#[cfg(test)]
pub(crate) mod tests;
mod upload;
mod voice;

pub(crate) use account::*;
pub use activity::*;
pub use dm::*;
pub use gateway::*;
pub use guild::*;
#[cfg(desktop)]
pub use hotkey::*;
pub use kook_channel::*;
pub use message::*;
pub use moderation::*;
pub use oopz_channel::*;
pub(crate) use routing::*;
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
    pub on_kook_expired: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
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
