use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use super::super::{
    AppState, VoiceSlot, VoiceState, lock, resolve_platform_for_channel,
    resolve_platform_for_guild, stop_share,
};
use super::denoise::apply_denoise_prefetch;
use super::prefs::mic_source;
use crate::audio::output::{self, Deafen};
use crate::error::{AppError, AppResult};
use crate::platform::Platform;
use crate::voice::{EndReason, MicPrefs, Sink, VoiceControl, VoiceEvent, VoiceSession};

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

fn route_voice_channel(
    state: &Mutex<AppState>,
    channel_id: &str,
    guild_id: Option<&str>,
    platform: Option<Platform>,
) -> AppResult<Platform> {
    if let Some(p) = platform {
        return Ok(p);
    }
    if let Some(g) = guild_id.filter(|s| !s.is_empty()) {
        let s = lock(state)?;
        let known = s.oopz_cache.area_of_channel(channel_id).is_some()
            || s.gate.guild_of(channel_id).is_some();
        drop(s);
        if !known {
            return resolve_platform_for_guild(state, g, None);
        }
    }
    resolve_platform_for_channel(state, channel_id, None)
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn join(
    channel_id: String,
    request: u64,
    audio: Option<JoinAudio>,
    password: Option<String>,
    platform: Option<Platform>,
    guild_id: Option<String>,
    app: AppHandle,
    state: &Mutex<AppState>,
    voice: &VoiceState,
) -> AppResult<u64> {
    let target_platform = route_voice_channel(state, &channel_id, guild_id.as_deref(), platform)?;
    let prepared = target_platform
        .backend()
        .prepare_voice_join(state, &channel_id)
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
    tokio::join!(stop_share(&app), async {
        if let Some(old) = old {
            old.leave().await;
        }
    });
    let mut slot = voice.0.lock().await;
    if slot.latest != request {
        return Err(AppError::Cancelled);
    }
    prepared.still_valid(state)?;
    let kook_logged = lock(state)?.token.is_some();
    slot.generation += 1;
    let generation = slot.generation;
    slot.talk.set(!slot.push_to_talk);
    let channel = channel_id.clone();
    let on_unauthorized = prepared.unauthorized_handler(app.clone());
    let sink_app = app.clone();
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
        if let Err(e) = sink_app.emit("voice://event", payload) {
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
    log::info!(
        "语音加入请求 platform={target_platform:?} channel_id={channel_id} request={request} generation={generation} audio_muted={muted} audio_deafened={deafened} mic_before_deaf={mic_before_deaf:?} ptt={} talk_open={} slot_muted={} slot_deafened={} input={:?}",
        slot.push_to_talk,
        slot.talk.open(),
        slot.muted,
        slot.deafened,
        slot.input
    );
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
    let mode = slot.denoise.mode();
    apply_denoise_prefetch(
        kook_logged,
        target_platform,
        slot.denoise.on() || peers_denoised,
        mode,
        |m| prepared.prefetch_denoise_license(m),
        &app,
    );
    slot.session = Some(prepared.start(channel_id, generation, sink, mic));
    Ok(generation)
}

pub(super) fn leave_voice_slot(
    slot: &mut VoiceSlot,
    request: Option<u64>,
    platform: Option<Platform>,
) -> (bool, Option<VoiceSession>) {
    let leave = match platform {
        None => true,
        Some(target) => slot.session.as_ref().is_some_and(|s| s.platform == target),
    };
    if !leave {
        if slot.session.is_none() {
            slot.note_leave(request);
        }
        return (false, None);
    }
    slot.note_leave(request);
    slot.talk.set(false);
    slot.stop_test();
    (true, slot.session.take())
}

pub(super) async fn leave(
    request: Option<u64>,
    platform: Option<Platform>,
    app: AppHandle,
    voice: &VoiceState,
) -> AppResult<()> {
    let (should_stop_share, old) = {
        let mut slot = voice.0.lock().await;
        leave_voice_slot(&mut slot, request, platform)
    };
    let left = old
        .as_ref()
        .map(|s| (s.platform, s.channel_id.clone(), s.generation));
    log::info!(
        "语音离开请求 request={request:?} platform={platform:?} stop_share={should_stop_share} left={left:?}"
    );
    if should_stop_share {
        tokio::join!(stop_share(&app), async {
            if let Some(s) = old {
                s.leave().await;
            }
        });
    }
    Ok(())
}

async fn control(voice: &VoiceState, generation: u64) -> AppResult<VoiceControl> {
    match &voice.0.lock().await.session {
        Some(s) if s.generation == generation && !s.is_finished() => Ok(s.control()),
        _ => Err(AppError::Other("语音已断开".into())),
    }
}

pub(super) async fn set_mic(generation: u64, paused: bool, voice: &VoiceState) -> AppResult<()> {
    log::info!("语音闭麦请求 generation={generation} muted={paused}");
    control(voice, generation).await?.pause(paused).await
}

pub(super) async fn set_deafen(
    generation: u64,
    deafened: bool,
    voice: &VoiceState,
) -> AppResult<()> {
    log::info!("语音关耳机请求 generation={generation} deafened={deafened}");
    control(voice, generation).await?.deafen(deafened).await
}
