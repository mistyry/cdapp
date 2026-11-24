use std::sync::Mutex;

use tauri::{AppHandle, State};

use super::{AppState, VoiceState, resolve_platform};
use crate::error::AppResult;
use crate::platform::Platform;

mod denoise;
mod ops;
mod prefs;
#[cfg(test)]
mod tests;

pub use denoise::watch_denoise;
pub use ops::JoinAudio;
pub use prefs::{AudioInputs, AudioOutputs, close_talk};

#[tauri::command]
pub async fn golive_allowed(
    platform: Option<Platform>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<bool> {
    resolve_platform(&state, platform)?
        .backend()
        .golive_allowed(&state)
        .await
}

#[tauri::command]
pub async fn voice_wake(voice: State<'_, VoiceState>) -> AppResult<()> {
    if let Some(s) = voice.0.lock().await.session.as_ref() {
        s.control().wake();
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn voice_join(
    channel_id: String,
    request: u64,
    audio: Option<JoinAudio>,
    password: Option<String>,
    platform: Option<Platform>,
    guild_id: Option<String>,
    app: AppHandle,
    state: State<'_, Mutex<AppState>>,
    voice: State<'_, VoiceState>,
) -> AppResult<u64> {
    ops::join(
        channel_id, request, audio, password, platform, guild_id, app, &state, &voice,
    )
    .await
}

#[tauri::command]
pub async fn voice_leave(
    request: Option<u64>,
    platform: Option<Platform>,
    app: AppHandle,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    ops::leave(request, platform, app, &voice).await
}

#[tauri::command]
pub async fn audio_inputs(voice: State<'_, VoiceState>) -> AppResult<AudioInputs> {
    prefs::audio_inputs(&voice).await
}

#[tauri::command]
pub async fn set_audio_input(id: Option<String>, voice: State<'_, VoiceState>) -> AppResult<()> {
    prefs::set_audio_input(id, &voice).await
}

#[tauri::command]
pub async fn voice_set_mic(
    generation: u64,
    paused: bool,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    ops::set_mic(generation, paused, &voice).await
}

#[tauri::command]
pub async fn voice_set_deafen(
    generation: u64,
    deafened: bool,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    ops::set_deafen(generation, deafened, &voice).await
}

#[tauri::command]
pub async fn audio_outputs(voice: State<'_, VoiceState>) -> AppResult<AudioOutputs> {
    prefs::audio_outputs(&voice).await
}

#[tauri::command]
pub async fn set_audio_output(id: Option<String>, voice: State<'_, VoiceState>) -> AppResult<()> {
    prefs::set_audio_output(id, &voice).await
}

#[tauri::command]
pub async fn voice_set_volume(
    user_id: String,
    percent: u16,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    prefs::set_volume(user_id, percent, &voice).await
}

#[tauri::command]
pub async fn voice_set_peer_denoise(
    user_id: String,
    on: bool,
    app: AppHandle,
    state: State<'_, Mutex<AppState>>,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    denoise::set_peer_denoise(user_id, on, app, &state, &voice).await
}

#[tauri::command]
pub async fn voice_set_master(percent: u16, voice: State<'_, VoiceState>) -> AppResult<()> {
    prefs::set_master(percent, &voice).await
}

#[tauri::command]
pub async fn voice_set_gain(percent: u16, voice: State<'_, VoiceState>) -> AppResult<u16> {
    prefs::set_gain(percent, &voice).await
}

#[tauri::command]
pub async fn voice_set_denoise(
    on: bool,
    mode: Option<crate::audio::denoise::Mode>,
    app: AppHandle,
    state: State<'_, Mutex<AppState>>,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    denoise::set_denoise(on, mode, app, &state, &voice).await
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
    prefs::set_switches(muted, deafened, &voice).await
}

#[tauri::command]
pub async fn voice_set_input_mode(
    push_to_talk: bool,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    prefs::set_input_mode(push_to_talk, &voice).await
}

#[tauri::command]
pub async fn voice_set_talk(open: bool, voice: State<'_, VoiceState>) -> AppResult<bool> {
    prefs::set_talk(open, &voice).await
}

#[tauri::command]
pub async fn mic_test(
    on: bool,
    request: Option<u64>,
    app: AppHandle,
    state: State<'_, Mutex<AppState>>,
    voice: State<'_, VoiceState>,
) -> AppResult<()> {
    prefs::mic_test(on, request, app, &state, &voice).await
}
