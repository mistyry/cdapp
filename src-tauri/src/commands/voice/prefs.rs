use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use super::super::{AppState, VoiceState, lock};
use super::denoise::need_license;
use crate::audio::capture::{InputDevice, Source};
use crate::audio::output::{self, OutputDevice};
use crate::error::{AppError, AppResult};
use crate::platform::Platform;

pub(super) fn mic_source(input: Option<String>) -> Source {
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioInputs {
    devices: Vec<InputDevice>,
    selected: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioOutputs {
    devices: Vec<OutputDevice>,
    selected: Option<String>,
}

pub(super) async fn audio_inputs(voice: &VoiceState) -> AppResult<AudioInputs> {
    let selected = voice.0.lock().await.input.clone();
    let devices = tauri::async_runtime::spawn_blocking(crate::audio::capture::input_devices)
        .await
        .map_err(|e| AppError::Other(e.to_string()))?
        .map_err(|e| AppError::Other(format!("无法读取音频设备：{e}")))?;
    Ok(AudioInputs { devices, selected })
}

pub(super) async fn set_audio_input(id: Option<String>, voice: &VoiceState) -> AppResult<()> {
    let mut slot = voice.0.lock().await;
    slot.input = id.filter(|s| !s.is_empty());
    slot.persist();
    if let Some(s) = slot.session.as_ref().filter(|s| !s.is_finished()) {
        s.control().set_source(mic_source(slot.input.clone()));
    }
    Ok(())
}

pub(super) async fn audio_outputs(voice: &VoiceState) -> AppResult<AudioOutputs> {
    let selected = voice.0.lock().await.output.clone();
    let devices = tauri::async_runtime::spawn_blocking(output::output_devices)
        .await
        .map_err(|e| AppError::Other(e.to_string()))?
        .map_err(|e| AppError::Other(format!("无法读取音频设备：{e}")))?;
    Ok(AudioOutputs { devices, selected })
}

pub(super) async fn set_audio_output(id: Option<String>, voice: &VoiceState) -> AppResult<()> {
    let mut slot = voice.0.lock().await;
    slot.output = id.filter(|s| !s.is_empty());
    slot.persist();
    if let Some(s) = slot.session.as_ref().filter(|s| !s.is_finished()) {
        s.control()
            .set_output(output::Sink::Device(slot.output.clone()));
    }
    Ok(())
}

pub(super) async fn set_volume(user_id: String, percent: u16, voice: &VoiceState) -> AppResult<()> {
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

pub(super) async fn set_master(percent: u16, voice: &VoiceState) -> AppResult<()> {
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

pub(super) async fn set_gain(percent: u16, voice: &VoiceState) -> AppResult<u16> {
    let slot = voice.0.lock().await;
    slot.gain.set(percent);
    slot.persist();
    Ok(slot.gain.percent())
}

pub(super) async fn set_switches(muted: bool, deafened: bool, voice: &VoiceState) -> AppResult<()> {
    let mut slot = voice.0.lock().await;
    let (prev_muted, prev_deafened) = (slot.muted, slot.deafened);
    log::info!("语音开关设置 muted={prev_muted}->{muted} deafened={prev_deafened}->{deafened}");
    if prev_muted != muted || prev_deafened != deafened {
        slot.muted = muted;
        slot.deafened = deafened;
        slot.persist();
    }
    Ok(())
}

pub(super) async fn set_input_mode(push_to_talk: bool, voice: &VoiceState) -> AppResult<()> {
    let mut slot = voice.0.lock().await;
    let prev = slot.push_to_talk;
    slot.talk.set(!push_to_talk);
    log::info!(
        "语音输入模式设置 prev_ptt={prev} push_to_talk={push_to_talk} talk_open={}",
        slot.talk.open()
    );
    if prev != push_to_talk {
        slot.push_to_talk = push_to_talk;
        slot.persist();
    }
    Ok(())
}

pub(super) async fn set_talk(open: bool, voice: &VoiceState) -> AppResult<bool> {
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

pub(super) struct AnyAccountGuard {
    kook: Option<crate::platform::AccountGuard>,
    oopz_uid: Option<String>,
}

impl AnyAccountGuard {
    pub(super) fn capture(state: &Mutex<AppState>) -> AppResult<Self> {
        let kook = Platform::Kook.backend().capture_account_guard(state).ok();
        let oopz_uid = lock(state)?.oopz.as_ref().map(|o| o.cred.uid.clone());
        if kook.is_none() && oopz_uid.is_none() {
            return Err(AppError::NotLoggedIn);
        }
        Ok(Self { kook, oopz_uid })
    }

    pub(super) fn matches(&self, state: &Mutex<AppState>) -> AppResult<bool> {
        let kook_same = match &self.kook {
            Some(g) => g.matches(state)?,
            None => false,
        };
        let oopz_same = self.oopz_uid.is_some()
            && lock(state)?.oopz.as_ref().map(|o| o.cred.uid.as_str()) == self.oopz_uid.as_deref();
        Ok(kook_same || oopz_same)
    }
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

pub(super) async fn mic_test(
    on: bool,
    request: Option<u64>,
    app: AppHandle,
    state: &Mutex<AppState>,
    voice: &VoiceState,
) -> AppResult<()> {
    let guard = if on {
        Some(AnyAccountGuard::capture(state)?)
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
        need_license(&app, state, voice).await;
        let mut slot = voice.0.lock().await;
        if generation != slot.test_generation {
            return Ok(());
        }
        if let Some(guard) = guard
            && !guard.matches(state)?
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
