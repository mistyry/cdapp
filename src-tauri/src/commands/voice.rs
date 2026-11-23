use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use super::{AppState, VoiceState};
use crate::audio::capture::{InputDevice, Source};
use crate::audio::output::{self, Deafen, OutputDevice};
use crate::error::{AppError, AppResult};
use crate::platform::Platform;
use crate::voice::{EndReason, MicPrefs, Sink, VoiceControl, VoiceEvent};

#[tauri::command]
pub async fn golive_allowed(state: State<'_, Mutex<AppState>>) -> AppResult<bool> {
    Platform::default().backend().golive_allowed(&state).await
}

#[tauri::command]
pub async fn voice_wake(voice: State<'_, VoiceState>) -> AppResult<()> {
    if let Some(s) = voice.0.lock().await.session.as_ref() {
        s.control().wake();
    }
    Ok(())
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct VoicePayload {
    generation: u64,
    channel_id: String,
    event: VoiceEvent,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinAudio {
    #[serde(default)]
    muted: bool,
    #[serde(default)]
    deafened: bool,
    mic_before_deaf: Option<bool>,
}

#[tauri::command]
pub async fn voice_join(
    channel_id: String,
    request: u64,
    audio: Option<JoinAudio>,
    password: Option<String>,
    app: AppHandle,
    state: State<'_, Mutex<AppState>>,
    voice: State<'_, VoiceState>,
) -> AppResult<u64> {
    let prepared = Platform::default()
        .backend()
        .prepare_voice_join(&state, &channel_id)
        .await?;
    let old = {
        let mut slot = voice.0.lock().await;
        if !slot.admit_join(request) {
            return Err(AppError::Cancelled);
        }
        slot.talk.set(false);
        slot.stop_test();
        slot.session.take()
    };
    tokio::join!(super::stop_share(&app), async {
        if let Some(old) = old {
            old.leave().await;
        }
    });
    let mut slot = voice.0.lock().await;
    if slot.latest != request {
        return Err(AppError::Cancelled);
    }
    prepared.still_valid(&state)?;
    slot.generation += 1;
    let generation = slot.generation;
    slot.talk.set(!slot.push_to_talk);
    let channel = channel_id.clone();
    let on_unauthorized = prepared.unauthorized_handler(app.clone());
    let sink: Sink = Arc::new(move |event: VoiceEvent| {
        let unauthorized = matches!(
            event,
            VoiceEvent::State {
                reason: Some(EndReason::Unauthorized),
                ..
            }
        );
        let message = match &event {
            VoiceEvent::State { message, .. } => message.clone().unwrap_or_default(),
            _ => String::new(),
        };
        let payload = VoicePayload {
            generation,
            channel_id: channel.clone(),
            event,
        };
        if let Err(e) = app.emit("voice://event", payload) {
            log::warn!("事件广播失败：{e}");
        }
        if unauthorized {
            on_unauthorized(message);
        }
    });
    let JoinAudio {
        muted,
        deafened,
        mic_before_deaf,
    } = audio.unwrap_or_default();
    #[allow(clippy::needless_update)]
    let mic = MicPrefs {
        muted: muted || deafened,
        source: mic_source(slot.input.clone()),
        gain: slot.gain.clone(),
        denoise: slot.denoise.clone(),
        talk: slot.talk.clone(),
        deafen: Deafen::with_mic_before(deafened, mic_before_deaf),
        output: output::Sink::Device(slot.output.clone()),
        volumes: slot.volumes.clone(),
        denoised: slot.denoised.clone(),
        master: slot.master.unwrap_or(100),
        password: password.filter(|p| !p.is_empty()),
        ..MicPrefs::default()
    };
    crate::audio::denoise::retry_kook();
    let peers_denoised = !slot.denoised.is_empty();
    if slot.denoise.on() || peers_denoised {
        prepared.prefetch_denoise_license(slot.denoise.mode());
    }
    slot.session = Some(prepared.start(channel_id, generation, sink, mic));
    Ok(generation)
}

#[tauri::command]
pub async fn voice_leave(
    request: Option<u64>,
    app: AppHandle,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    let old = {
        let mut slot = voice.0.lock().await;
        slot.note_leave(request);
        slot.talk.set(false);
        slot.stop_test();
        slot.session.take()
    };
    tokio::join!(super::stop_share(&app), async {
        if let Some(s) = old {
            s.leave().await;
        }
    });
    Ok(())
}

fn mic_source(input: Option<String>) -> Source {
    #[cfg(feature = "test-media")]
    if let Some(f) = std::env::var("CDAPP_MIC_TONE")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|f| *f > 0.0 && *f < 20_000.0)
    {
        return Source::Tone(f);
    }
    Source::Device(input)
}

#[tauri::command]
pub async fn audio_inputs(voice: State<'_, VoiceState>) -> AppResult<AudioInputs> {
    let selected = voice.0.lock().await.input.clone();
    let devices = tauri::async_runtime::spawn_blocking(crate::audio::capture::input_devices)
        .await
        .map_err(|e| AppError::Other(e.to_string()))?
        .map_err(|e| AppError::Other(format!("无法读取音频设备：{e}")))?;
    Ok(AudioInputs { devices, selected })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioInputs {
    devices: Vec<InputDevice>,
    selected: Option<String>,
}

#[tauri::command]
pub async fn set_audio_input(id: Option<String>, voice: State<'_, VoiceState>) -> AppResult<()> {
    let mut slot = voice.0.lock().await;
    slot.input = id.filter(|s| !s.is_empty());
    slot.persist();
    if let Some(s) = slot.session.as_ref().filter(|s| !s.is_finished()) {
        s.control().set_source(mic_source(slot.input.clone()));
    }
    Ok(())
}

#[tauri::command]
pub async fn voice_set_mic(
    generation: u64,
    paused: bool,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    let control = match &voice.0.lock().await.session {
        Some(s) if s.generation == generation && !s.is_finished() => s.control(),
        _ => return Err(AppError::Other("语音已断开".into())),
    };
    control.pause(paused).await
}

async fn control(voice: &State<'_, VoiceState>, generation: u64) -> AppResult<VoiceControl> {
    match &voice.0.lock().await.session {
        Some(s) if s.generation == generation && !s.is_finished() => Ok(s.control()),
        _ => Err(AppError::Other("语音已断开".into())),
    }
}

#[tauri::command]
pub async fn voice_set_deafen(
    generation: u64,
    deafened: bool,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    control(&voice, generation).await?.deafen(deafened).await
}

#[tauri::command]
pub async fn audio_outputs(voice: State<'_, VoiceState>) -> AppResult<AudioOutputs> {
    let selected = voice.0.lock().await.output.clone();
    let devices = tauri::async_runtime::spawn_blocking(output::output_devices)
        .await
        .map_err(|e| AppError::Other(e.to_string()))?
        .map_err(|e| AppError::Other(format!("无法读取音频设备：{e}")))?;
    Ok(AudioOutputs { devices, selected })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioOutputs {
    devices: Vec<OutputDevice>,
    selected: Option<String>,
}

#[tauri::command]
pub async fn set_audio_output(id: Option<String>, voice: State<'_, VoiceState>) -> AppResult<()> {
    let mut slot = voice.0.lock().await;
    slot.output = id.filter(|s| !s.is_empty());
    slot.persist();
    if let Some(s) = slot.session.as_ref().filter(|s| !s.is_finished()) {
        s.control()
            .set_output(output::Sink::Device(slot.output.clone()));
    }
    Ok(())
}

#[tauri::command]
pub async fn voice_set_volume(
    user_id: String,
    percent: u16,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    let percent = percent.min(crate::audio::mixer::MAX_VOLUME);
    let mut slot = voice.0.lock().await;
    if percent == 100 {
        slot.volumes.remove(&user_id);
    } else {
        slot.volumes.insert(user_id.clone(), percent);
    }
    if let Some(s) = slot.session.as_ref().filter(|s| !s.is_finished()) {
        s.control().set_volume(user_id, percent);
    }
    Ok(())
}

#[tauri::command]
pub async fn voice_set_peer_denoise(
    user_id: String,
    on: bool,
    state: State<'_, Mutex<AppState>>,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    let mut slot = voice.0.lock().await;
    if on {
        slot.denoised.insert(user_id.clone());
    } else {
        slot.denoised.remove(&user_id);
    }
    if let Some(s) = slot.session.as_ref().filter(|s| !s.is_finished()) {
        s.control().set_peer_denoise(user_id, on);
    }
    let platform = slot.active_platform();
    let mode = slot.denoise.mode();
    drop(slot);
    if on {
        platform.backend().prefetch_denoise_license(&state, mode);
    }
    Ok(())
}

#[tauri::command]
pub async fn voice_set_master(percent: u16, voice: State<'_, VoiceState>) -> AppResult<()> {
    let percent = percent.min(crate::audio::mixer::MAX_VOLUME);
    let mut slot = voice.0.lock().await;
    slot.master = Some(percent);
    slot.persist();
    if let Some(t) = &slot.test {
        t.set_master(percent);
    }
    if let Some(s) = slot.session.as_ref().filter(|s| !s.is_finished()) {
        s.control().set_master(percent);
    }
    Ok(())
}

#[tauri::command]
pub async fn voice_set_gain(percent: u16, voice: State<'_, VoiceState>) -> AppResult<u16> {
    let slot = voice.0.lock().await;
    slot.gain.set(percent);
    slot.persist();
    Ok(slot.gain.percent())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DenoisePlan {
    None,
    EnsureKook,
    FallbackRnnoise,
}

fn plan_denoise(
    kook_logged: bool,
    platform: Platform,
    on: bool,
    mode: crate::audio::denoise::Mode,
) -> DenoisePlan {
    if !on || mode != crate::audio::denoise::Mode::Kook {
        return DenoisePlan::None;
    }
    if kook_logged && platform == Platform::Kook {
        DenoisePlan::EnsureKook
    } else {
        DenoisePlan::FallbackRnnoise
    }
}

struct AnyAccountGuard {
    kook: Option<crate::platform::AccountGuard>,
    oopz_uid: Option<String>,
}

impl AnyAccountGuard {
    fn capture(state: &Mutex<AppState>) -> AppResult<Self> {
        let kook = Platform::Kook.backend().capture_account_guard(state).ok();
        let oopz_uid = super::lock(state)?
            .oopz
            .as_ref()
            .map(|o| o.cred.uid.clone());
        if kook.is_none() && oopz_uid.is_none() {
            return Err(AppError::NotLoggedIn);
        }
        Ok(Self { kook, oopz_uid })
    }

    fn matches(&self, state: &Mutex<AppState>) -> AppResult<bool> {
        let kook_same = match &self.kook {
            Some(g) => g.matches(state)?,
            None => false,
        };
        let oopz_same = self.oopz_uid.is_some()
            && super::lock(state)?
                .oopz
                .as_ref()
                .map(|o| o.cred.uid.as_str())
                == self.oopz_uid.as_deref();
        Ok(kook_same || oopz_same)
    }
}

async fn need_license(
    app: &AppHandle,
    state: &State<'_, Mutex<AppState>>,
    voice: &State<'_, VoiceState>,
) {
    let d = voice.0.lock().await.denoise.clone();
    let kook_logged = super::lock(state).is_ok_and(|s| s.token.is_some());
    match plan_denoise(kook_logged, Platform::Kook, d.on(), d.mode()) {
        DenoisePlan::None => {}
        DenoisePlan::EnsureKook => {
            Platform::Kook
                .backend()
                .prefetch_denoise_license(state, d.mode());
        }
        DenoisePlan::FallbackRnnoise => {
            crate::audio::denoise::set_license(None);
            if let Err(e) = app.emit("denoise://fallback", "未登录 KOOK") {
                log::warn!("事件广播失败：{e}");
            }
        }
    }
}

pub fn watch_denoise(app: &AppHandle, denoise: &crate::audio::denoise::Denoise) {
    let app = app.clone();
    denoise.on_fail(Box::new(move |reason| {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = app.emit("denoise://fallback", reason) {
                log::warn!("事件广播失败：{e}");
            }
        });
    }));
}

async fn set_denoise_with<E, Fut, F, P>(
    on: bool,
    mode: Option<crate::audio::denoise::Mode>,
    state: &Mutex<AppState>,
    voice: &VoiceState,
    ensure_license: E,
    on_fallback: F,
    persist: P,
) -> AppResult<()>
where
    E: FnOnce(crate::audio::denoise::Mode) -> Fut,
    Fut: Future<Output = AppResult<()>>,
    F: FnOnce(&str),
    P: FnOnce(&super::VoiceSlot),
{
    let (seq, platform, mode) = {
        let mut slot = voice.0.lock().await;
        slot.denoise_seq = slot.denoise_seq.wrapping_add(1);
        (
            slot.denoise_seq,
            slot.active_platform(),
            mode.unwrap_or_else(|| slot.denoise.mode()),
        )
    };
    let kook_logged = super::lock(state)?.token.is_some();
    match plan_denoise(kook_logged, platform, on, mode) {
        DenoisePlan::None => {}
        DenoisePlan::EnsureKook => {
            ensure_license(mode).await?;
        }
        DenoisePlan::FallbackRnnoise => {
            crate::audio::denoise::set_license(None);
            on_fallback("未登录 KOOK");
        }
    }
    let slot = voice.0.lock().await;
    if slot.denoise_seq != seq {
        return Ok(());
    }
    crate::audio::denoise::retry_kook();
    slot.denoise.set_mode(mode);
    slot.denoise.set(on);
    persist(&slot);
    Ok(())
}

#[tauri::command]
pub async fn voice_set_denoise(
    on: bool,
    mode: Option<crate::audio::denoise::Mode>,
    app: AppHandle,
    state: State<'_, Mutex<AppState>>,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    set_denoise_with(
        on,
        mode,
        &state,
        &voice,
        |m| Platform::Kook.backend().ensure_denoise_license(&state, m),
        |reason| {
            if let Err(e) = app.emit("denoise://fallback", reason) {
                log::warn!("事件广播失败：{e}");
            }
        },
        super::VoiceSlot::persist,
    )
    .await
}

#[tauri::command]
pub async fn audio_prefs(
    voice: State<'_, VoiceState>,
) -> AppResult<crate::audio::store::AudioPrefs> {
    Ok(voice.0.lock().await.prefs())
}

#[tauri::command]
pub async fn set_voice_switches(
    muted: bool,
    deafened: bool,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    let mut slot = voice.0.lock().await;
    if slot.muted != muted || slot.deafened != deafened {
        slot.muted = muted;
        slot.deafened = deafened;
        slot.persist();
    }
    Ok(())
}

#[tauri::command]
pub async fn voice_set_input_mode(
    push_to_talk: bool,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    let mut slot = voice.0.lock().await;
    slot.talk.set(!push_to_talk);
    if slot.push_to_talk != push_to_talk {
        slot.push_to_talk = push_to_talk;
        slot.persist();
    }
    Ok(())
}

#[tauri::command]
pub async fn voice_set_talk(open: bool, voice: State<'_, VoiceState>) -> AppResult<bool> {
    let slot = voice.0.lock().await;
    let asked = open;
    let open = open || !slot.push_to_talk;
    slot.talk.set(open);
    log::info!(
        "说话门 请求{} 结果{} 按键说话{} 语音{}",
        u8::from(asked),
        u8::from(open),
        u8::from(slot.push_to_talk),
        u8::from(slot.session.is_some())
    );
    Ok(open)
}

pub fn close_talk<R: tauri::Runtime>(app: &AppHandle<R>) {
    use tauri::Manager;
    let Some(voice) = app.try_state::<VoiceState>() else {
        return;
    };
    if let Ok(slot) = voice.0.try_lock() {
        slot.talk.set(!slot.push_to_talk);
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let voice = app.state::<VoiceState>();
        let slot = voice.0.lock().await;
        slot.talk.set(!slot.push_to_talk);
    });
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum MicTestEvent {
    Level {
        request: Option<u64>,
        level: u8,
    },
    Failed {
        request: Option<u64>,
        message: String,
    },
}

#[tauri::command]
pub async fn mic_test(
    on: bool,
    request: Option<u64>,
    app: AppHandle,
    state: State<'_, Mutex<AppState>>,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    let guard = if on {
        Some(AnyAccountGuard::capture(&state)?)
    } else {
        None
    };
    let generation = {
        let mut slot = voice.0.lock().await;
        if !slot.admit_test(request) {
            return Ok(());
        }
        slot.stop_test();
        slot.test_generation
    };
    if on {
        need_license(&app, &state, &voice).await;
        let mut slot = voice.0.lock().await;
        if generation != slot.test_generation {
            return Ok(());
        }
        if let Some(guard) = guard
            && !guard.matches(&state)?
        {
            return Err(AppError::Cancelled);
        }
        if slot.session.as_ref().is_some_and(|s| !s.is_finished()) {
            return Err(AppError::Other("语音通话中无法测试麦克风".into()));
        }
        crate::audio::denoise::retry_kook();
        let (a, b) = (app.clone(), app);
        slot.test = Some(crate::audio::loopback::Loopback::start(
            slot.input.clone(),
            slot.output.clone(),
            slot.gain.clone(),
            slot.denoise.clone(),
            slot.master.unwrap_or(100),
            move |level| {
                let _ = a.emit("mic-test://event", MicTestEvent::Level { request, level });
            },
            move |message| {
                let _ = b.emit(
                    "mic-test://event",
                    MicTestEvent::Failed { request, message },
                );
            },
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::denoise::Mode;
    use crate::oopz::auth::{OopzCredential, OopzSession};

    #[test]
    fn denoise_plan_falls_back_to_rnnoise_when_kook_not_logged_in() {
        assert_eq!(
            plan_denoise(false, Platform::Kook, true, Mode::Kook),
            DenoisePlan::FallbackRnnoise
        );
        assert_eq!(
            plan_denoise(true, Platform::Oopz, true, Mode::Kook),
            DenoisePlan::FallbackRnnoise
        );
        assert_eq!(
            plan_denoise(true, Platform::Kook, true, Mode::Kook),
            DenoisePlan::EnsureKook
        );
        assert_eq!(
            plan_denoise(false, Platform::Kook, true, Mode::Rnnoise),
            DenoisePlan::None
        );
        assert_eq!(
            plan_denoise(false, Platform::Kook, false, Mode::Kook),
            DenoisePlan::None
        );
    }

    #[test]
    fn mic_test_guard_accepts_either_platform_and_rejects_logged_out() {
        let state = Mutex::new(AppState::default());
        assert!(matches!(
            AnyAccountGuard::capture(&state),
            Err(AppError::NotLoggedIn)
        ));

        state.lock().unwrap().oopz = Some(OopzSession {
            cred: OopzCredential {
                uid: "o1".into(),
                signature: "sig".into(),
                device_id: "dev".into(),
                ..Default::default()
            },
        });
        let oopz_guard = AnyAccountGuard::capture(&state).unwrap();
        assert!(oopz_guard.matches(&state).unwrap());

        state.lock().unwrap().oopz = None;
        assert!(!oopz_guard.matches(&state).unwrap());

        state.lock().unwrap().token = Some("k1".into());
        let kook_guard = AnyAccountGuard::capture(&state).unwrap();
        assert!(kook_guard.matches(&state).unwrap());
        state.lock().unwrap().token = Some("k2".into());
        assert!(!kook_guard.matches(&state).unwrap());
    }

    #[tokio::test]
    async fn voice_set_denoise_ignores_stale_sequence_after_newer_switch() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::sync::Notify;

        let state = Mutex::new(AppState {
            token: Some("k1".into()),
            ..AppState::default()
        });
        let voice = VoiceState::default();
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let persist_calls = AtomicUsize::new(0);

        let e = entered.clone();
        let r = release.clone();
        let first = set_denoise_with(
            true,
            Some(Mode::Kook),
            &state,
            &voice,
            |_| async move {
                e.notify_one();
                r.notified().await;
                Ok(())
            },
            |_| {},
            |_| {
                persist_calls.fetch_add(1, Ordering::SeqCst);
            },
        );
        let second = async {
            entered.notified().await;
            set_denoise_with(
                false,
                Some(Mode::Rnnoise),
                &state,
                &voice,
                |_| async { Ok(()) },
                |_| {},
                |_| {
                    persist_calls.fetch_add(1, Ordering::SeqCst);
                },
            )
            .await
            .unwrap();
            release.notify_one();
        };

        let (first_res, ()) = tokio::join!(first, second);
        first_res.unwrap();

        let slot = voice.0.lock().await;
        assert_eq!(slot.denoise.mode(), Mode::Rnnoise);
        assert!(!slot.denoise.on());
        assert_eq!(slot.denoise_seq, 2);
        assert_eq!(persist_calls.load(Ordering::SeqCst), 1);
    }
}
