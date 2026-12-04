pub mod ffi {
    use std::ffi::{c_char, c_void};

    use crate::{EventFn, FrameFn, PeerFn, RawLive, RawWatch};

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
            peer_cb: Option<PeerFn>,
            data_cb: Option<VoiceDataFn>,
            user: *mut c_void,
            sdk_rc: *mut i32,
        ) -> i32;
        pub fn agora_watch_rejoin(sdk_rc: *mut i32) -> i32;
        pub fn agora_watch_token(token: *const c_char, sdk_rc: *mut i32) -> i32;
        pub fn agora_watch_volume(volume: i32, sdk_rc: *mut i32) -> i32;
        pub fn agora_watch_send_data(data: *const u8, len: i32, sdk_rc: *mut i32) -> i32;
        pub fn agora_watch_stop();
        pub fn agora_live_start(
            live: *const RawLive,
            cb: EventFn,
            peer_cb: Option<PeerFn>,
            data_cb: Option<VoiceDataFn>,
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
        pub fn agora_live_send_data(data: *const u8, len: i32, sdk_rc: *mut i32) -> i32;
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
