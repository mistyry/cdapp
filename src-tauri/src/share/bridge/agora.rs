use std::ffi::{CStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use tokio::sync::mpsc::UnboundedSender;

use super::{BridgeError, check, cstr};

pub const VOICE_FRAME_SAMPLES: usize = 480;

pub(super) mod ffi {
    use super::super::{EventFn, FrameFn, RawLive, RawWatch};
    use std::ffi::{c_char, c_void};

    #[repr(C)]
    pub struct RawVoice {
        pub app_id: *const c_char,
        pub room: *const c_char,
        pub uid: *const c_char,
        pub token: *const c_char,
    }

    #[repr(C)]
    #[derive(Debug, Clone, Copy, Default)]
    pub struct RawTelemetry {
        pub pushing: i32,
        pub watching: i32,
        pub voice_active: i32,
        pub voice_uid: u32,
        pub voice_rtt_ms: i32,
        pub voice_tx_kbps: i32,
        pub voice_rx_kbps: i32,
        pub voice_tx_loss: i32,
        pub voice_rx_loss: i32,
        pub voice_pcm_in_frames: u64,
        pub voice_pcm_out_frames: u64,
        pub push_kbps: i32,
        pub push_fps: i32,
        pub watch_kbps: i32,
    }

    pub type VoicePcmFn = unsafe extern "C" fn(*mut c_void, u32, *const i16, i32, i32, i32);
    pub type VoiceDataFn = unsafe extern "C" fn(*mut c_void, u32, i32, *const u8, i32);

    unsafe extern "C" {
        pub fn agora_load(dir: *const u16, win32_error: *mut u32) -> i32;
        pub fn agora_version() -> *const c_char;
        pub fn agora_log(file: *const c_char);
        pub fn agora_watch_start(
            watch: *const RawWatch,
            cb: EventFn,
            frame: FrameFn,
            user: *mut c_void,
            sdk_rc: *mut i32,
        ) -> i32;
        pub fn agora_watch_rejoin(sdk_rc: *mut i32) -> i32;
        pub fn agora_watch_token(token: *const c_char, sdk_rc: *mut i32) -> i32;
        pub fn agora_watch_volume(volume: i32, sdk_rc: *mut i32) -> i32;
        pub fn agora_watch_stop();
        pub fn agora_live_start(
            live: *const RawLive,
            cb: EventFn,
            user: *mut c_void,
            sdk_rc: *mut i32,
        ) -> i32;
        pub fn agora_publish(sdk_rc: *mut i32) -> i32;
        pub fn agora_encoder(
            width: i32,
            height: i32,
            frame_rate: i32,
            max_kbps: i32,
            sdk_rc: *mut i32,
        ) -> i32;
        pub fn agora_token(token: *const c_char, sdk_rc: *mut i32) -> i32;
        pub fn agora_pause(paused: i32, sdk_rc: *mut i32) -> i32;
        pub fn agora_live_stop();
        pub fn agora_push_audio(pcm: *const i16, frames: i32, sdk_rc: *mut i32) -> i32;
        pub fn agora_own_start(
            cb: EventFn,
            frame: FrameFn,
            user: *mut c_void,
            sdk_rc: *mut i32,
        ) -> i32;
        pub fn agora_own_key_frame() -> i32;
        pub fn agora_own_stop();
        pub fn agora_voice_join(
            cfg: *const RawVoice,
            cb: EventFn,
            pcm_cb: VoicePcmFn,
            data_cb: VoiceDataFn,
            user: *mut c_void,
            sdk_rc: *mut i32,
        ) -> i32;
        pub fn agora_voice_leave();
        pub fn agora_voice_token(token: *const c_char, sdk_rc: *mut i32) -> i32;
        pub fn agora_voice_push_pcm(pcm: *const i16, samples: i32, sdk_rc: *mut i32) -> i32;
        pub fn agora_voice_set_mic_mute(muted: i32, sdk_rc: *mut i32) -> i32;
        pub fn agora_voice_set_deafen(deafened: i32, sdk_rc: *mut i32) -> i32;
        pub fn agora_voice_send_data(data: *const u8, len: i32, sdk_rc: *mut i32) -> i32;
        pub fn agora_telemetry(out: *mut RawTelemetry);
    }
}

pub(crate) fn load(dir: &Path) -> Result<(), BridgeError> {
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut win32 = 0u32;
    let rc = unsafe { ffi::agora_load(wide.as_ptr(), &raw mut win32) };
    check(rc, win32.cast_signed())
}

#[must_use]
pub fn version() -> String {
    unsafe { CStr::from_ptr(ffi::agora_version()) }
        .to_string_lossy()
        .into_owned()
}

#[allow(clippy::missing_errors_doc)]
pub fn log(file: &Path) -> Result<(), BridgeError> {
    let s = cstr(&file.to_string_lossy())?;
    unsafe { ffi::agora_log(s.as_ptr()) };
    Ok(())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Telemetry {
    pub pushing: bool,
    pub watching: bool,
    pub voice_active: bool,
    pub voice_uid: u32,
    pub voice_rtt_ms: i32,
    pub voice_tx_kbps: i32,
    pub voice_rx_kbps: i32,
    pub voice_tx_loss: i32,
    pub voice_rx_loss: i32,
    pub voice_pcm_in_frames: u64,
    pub voice_pcm_out_frames: u64,
    pub push_kbps: i32,
    pub push_fps: i32,
    pub watch_kbps: i32,
}

#[must_use]
pub fn telemetry() -> Telemetry {
    let mut raw = ffi::RawTelemetry::default();
    unsafe { ffi::agora_telemetry(&raw mut raw) };
    Telemetry {
        pushing: raw.pushing != 0,
        watching: raw.watching != 0,
        voice_active: raw.voice_active != 0,
        voice_uid: raw.voice_uid,
        voice_rtt_ms: raw.voice_rtt_ms,
        voice_tx_kbps: raw.voice_tx_kbps,
        voice_rx_kbps: raw.voice_rx_kbps,
        voice_tx_loss: raw.voice_tx_loss,
        voice_rx_loss: raw.voice_rx_loss,
        voice_pcm_in_frames: raw.voice_pcm_in_frames,
        voice_pcm_out_frames: raw.voice_pcm_out_frames,
        push_kbps: raw.push_kbps,
        push_fps: raw.push_fps,
        watch_kbps: raw.watch_kbps,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceEvent {
    Joined(u32),
    Rejoined(u32),
    ConnectionState {
        state: i32,
        reason: i32,
    },
    UserJoined(u32),
    UserOffline {
        uid: u32,
        reason: i32,
    },
    TokenWillExpire,
    RequestToken,
    Volume {
        uid: u32,
        volume: u8,
        vad: u8,
        total: u8,
    },
    RtcStats {
        rtt_ms: u32,
        tx_kbps: u32,
        rx_kbps: u32,
        tx_loss: u8,
    },
    NetworkQuality {
        uid: u32,
        tx: i32,
        rx: i32,
    },
    LocalAudioStats {
        sent_kbps: i32,
        tx_loss: i32,
    },
    RemoteAudioStats {
        uid: u32,
        rx_kbps: i32,
        rx_loss: i32,
        jitter_ms: i32,
    },
    Error(i32),
    Leave(u32),
    DataStream {
        uid: u32,
        stream_id: i32,
        data: Vec<u8>,
    },
}

pub type PcmCallback = Box<dyn Fn(u32, &[i16], u32, u16) + Send + Sync>;

pub struct VoiceSink {
    pub events: UnboundedSender<VoiceEvent>,
    pub pcm: PcmCallback,
}

pub struct Voice {
    sink: *mut VoiceSink,
}

unsafe impl Send for Voice {}

fn clamp_u8(v: i32) -> u8 {
    u8::try_from(v.clamp(0, i32::from(u8::MAX))).unwrap_or(0)
}

fn map_voice_event(kind: i32, a: i32, b: i32, c: i32, d: i32) -> Option<VoiceEvent> {
    Some(match kind {
        1 => VoiceEvent::Joined(a.cast_unsigned()),
        2 => VoiceEvent::Rejoined(a.cast_unsigned()),
        3 => VoiceEvent::ConnectionState {
            state: a,
            reason: b,
        },
        4 => VoiceEvent::UserJoined(a.cast_unsigned()),
        5 => VoiceEvent::UserOffline {
            uid: a.cast_unsigned(),
            reason: b,
        },
        6 => VoiceEvent::TokenWillExpire,
        7 => VoiceEvent::RequestToken,
        8 => VoiceEvent::Volume {
            uid: a.cast_unsigned(),
            volume: clamp_u8(b),
            vad: clamp_u8(c),
            total: clamp_u8(d),
        },
        9 => VoiceEvent::RtcStats {
            rtt_ms: a.max(0).cast_unsigned(),
            tx_kbps: b.max(0).cast_unsigned(),
            rx_kbps: c.max(0).cast_unsigned(),
            tx_loss: clamp_u8(d),
        },
        10 => VoiceEvent::NetworkQuality {
            uid: a.cast_unsigned(),
            tx: b,
            rx: c,
        },
        11 => VoiceEvent::LocalAudioStats {
            sent_kbps: a,
            tx_loss: b,
        },
        12 => VoiceEvent::RemoteAudioStats {
            uid: a.cast_unsigned(),
            rx_kbps: b,
            rx_loss: c,
            jitter_ms: d,
        },
        13 => VoiceEvent::Error(a),
        14 => VoiceEvent::Leave(a.max(0).cast_unsigned()),
        _ => return None,
    })
}

unsafe extern "C" fn on_voice_event(user: *mut c_void, kind: i32, a: i32, b: i32, c: i32, d: i32) {
    if user.is_null() {
        return;
    }
    if let Some(ev) = map_voice_event(kind, a, b, c, d) {
        let sink = unsafe { &*user.cast::<VoiceSink>() };
        let _ = sink.events.send(ev);
    }
}

unsafe extern "C" fn on_voice_pcm(
    user: *mut c_void,
    uid: u32,
    pcm: *const i16,
    samples: i32,
    sample_rate: i32,
    channels: i32,
) {
    if user.is_null() || pcm.is_null() || samples <= 0 || sample_rate <= 0 || channels <= 0 {
        return;
    }
    let sink = unsafe { &*user.cast::<VoiceSink>() };
    let total = usize::try_from(samples).unwrap_or(0) * usize::try_from(channels).unwrap_or(1);
    if total == 0 {
        return;
    }
    let slice = unsafe { std::slice::from_raw_parts(pcm, total) };
    (sink.pcm)(
        uid,
        slice,
        sample_rate.cast_unsigned(),
        u16::try_from(channels).unwrap_or(1),
    );
}

unsafe extern "C" fn on_voice_data(
    user: *mut c_void,
    uid: u32,
    stream_id: i32,
    data: *const u8,
    len: i32,
) {
    if user.is_null() || data.is_null() || len <= 0 {
        return;
    }
    let sink = unsafe { &*user.cast::<VoiceSink>() };
    let n = usize::try_from(len).unwrap_or(0);
    if n == 0 {
        return;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, n) }.to_vec();
    let _ = sink.events.send(VoiceEvent::DataStream {
        uid,
        stream_id,
        data: bytes,
    });
}

impl Voice {
    pub(crate) fn join(
        app_id: &str,
        room: &str,
        uid: &str,
        token: &str,
        sink: VoiceSink,
    ) -> Result<Self, BridgeError> {
        let a = cstr(app_id)?;
        let r = cstr(room)?;
        let u = cstr(uid)?;
        let t = cstr(token)?;
        let raw = ffi::RawVoice {
            app_id: a.as_ptr(),
            room: r.as_ptr(),
            uid: u.as_ptr(),
            token: t.as_ptr(),
        };
        let sink = Box::into_raw(Box::new(sink));
        let mut sdk = 0i32;
        let rc = unsafe {
            ffi::agora_voice_join(
                &raw const raw,
                on_voice_event,
                on_voice_pcm,
                on_voice_data,
                sink.cast(),
                &raw mut sdk,
            )
        };
        if let Err(e) = check(rc, sdk) {
            drop(unsafe { Box::from_raw(sink) });
            return Err(e);
        }
        Ok(Self { sink })
    }

    #[allow(clippy::unused_self)]
    pub(crate) fn token(&self, token: &str) -> Result<(), BridgeError> {
        let t = cstr(token)?;
        let mut sdk = 0i32;
        let rc = unsafe { ffi::agora_voice_token(t.as_ptr(), &raw mut sdk) };
        check(rc, sdk)
    }

    #[allow(clippy::unused_self)]
    pub(crate) fn set_mic_mute(&self, muted: bool) -> Result<(), BridgeError> {
        let mut sdk = 0i32;
        let rc = unsafe { ffi::agora_voice_set_mic_mute(i32::from(muted), &raw mut sdk) };
        check(rc, sdk)
    }

    #[allow(clippy::unused_self)]
    pub(crate) fn set_deafen(&self, deafened: bool) -> Result<(), BridgeError> {
        let mut sdk = 0i32;
        let rc = unsafe { ffi::agora_voice_set_deafen(i32::from(deafened), &raw mut sdk) };
        check(rc, sdk)
    }

    #[allow(clippy::unused_self)]
    pub(crate) fn send_data(&self, data: &[u8]) -> Result<(), BridgeError> {
        let len = i32::try_from(data.len()).map_err(|_| BridgeError::DataStream(-2))?;
        let mut sdk = 0i32;
        let rc = unsafe { ffi::agora_voice_send_data(data.as_ptr(), len, &raw mut sdk) };
        check(rc, sdk)
    }
}

pub(crate) fn voice_push_pcm(pcm: &[i16]) -> Result<(), BridgeError> {
    for chunk in pcm.chunks(VOICE_FRAME_SAMPLES) {
        let samples = i32::try_from(chunk.len()).unwrap_or(0);
        if samples == 0 {
            continue;
        }
        let mut sdk = 0i32;
        let rc = unsafe { ffi::agora_voice_push_pcm(chunk.as_ptr(), samples, &raw mut sdk) };
        check(rc, sdk)?;
    }
    Ok(())
}

impl Drop for Voice {
    fn drop(&mut self) {
        unsafe { ffi::agora_voice_leave() };
        drop(unsafe { Box::from_raw(self.sink) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_event_mapping() {
        assert_eq!(
            map_voice_event(1, 42, 0, 0, 0),
            Some(VoiceEvent::Joined(42))
        );
        assert_eq!(
            map_voice_event(6, 0, 0, 0, 0),
            Some(VoiceEvent::TokenWillExpire)
        );
        assert_eq!(
            map_voice_event(9, 13, 65, 41, 1),
            Some(VoiceEvent::RtcStats {
                rtt_ms: 13,
                tx_kbps: 65,
                rx_kbps: 41,
                tx_loss: 1,
            })
        );
        assert_eq!(map_voice_event(99, 0, 0, 0, 0), None);
    }

    #[test]
    fn pcm_60ms_slices_to_six_10ms_frames() {
        let frame = vec![1i16; 2880];
        let chunks: Vec<usize> = frame
            .chunks(VOICE_FRAME_SAMPLES)
            .map(<[i16]>::len)
            .collect();
        assert_eq!(chunks, vec![480, 480, 480, 480, 480, 480]);
    }
}
