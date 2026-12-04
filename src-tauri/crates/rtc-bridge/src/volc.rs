pub mod ffi {
    use std::ffi::{c_char, c_void};

    use crate::{EventFn, FrameFn, PeerFn, RawLive, RawSource, RawWatch};

    unsafe extern "C" {
        pub fn volc_start() -> i32;
        pub fn volc_stop();
        pub fn volc_load(dir: *const u16, win32_error: *mut u32) -> i32;
        pub fn volc_version() -> *const c_char;
        pub fn volc_log(dir: *const c_char) -> i32;
        pub fn volc_sources(out: *mut RawSource, cap: i32) -> i32;
        pub fn volc_thumbnail(
            kind: i32,
            id: u64,
            max_w: i32,
            max_h: i32,
            out: *mut u8,
            w: *mut i32,
            h: *mut i32,
        ) -> i32;
        pub fn volc_preview_open() -> i32;
        pub fn volc_preview_close();
        pub fn volc_live_start(
            live: *const RawLive,
            cb: EventFn,
            peer_cb: Option<PeerFn>,
            user: *mut c_void,
            sdk_rc: *mut i32,
        ) -> i32;
        pub fn volc_publish(sdk_rc: *mut i32) -> i32;
        pub fn volc_encoder(
            width: i32,
            height: i32,
            frame_rate: i32,
            max_kbps: i32,
            sdk_rc: *mut i32,
        ) -> i32;
        pub fn volc_token(token: *const c_char, sdk_rc: *mut i32) -> i32;
        pub fn volc_pause(paused: i32, sdk_rc: *mut i32) -> i32;
        pub fn volc_live_stop();
        pub fn volc_push_audio(pcm: *const i16, frames: i32, sdk_rc: *mut i32) -> i32;
        pub fn volc_watch_start(
            watch: *const RawWatch,
            cb: EventFn,
            frame: FrameFn,
            peer_cb: Option<PeerFn>,
            user: *mut c_void,
            sdk_rc: *mut i32,
        ) -> i32;
        pub fn volc_watch_subscribe(sdk_rc: *mut i32) -> i32;
        pub fn volc_watch_key_frame(sdk_rc: *mut i32) -> i32;
        pub fn volc_watch_token(token: *const c_char, sdk_rc: *mut i32) -> i32;
        pub fn volc_watch_volume(volume: i32, sdk_rc: *mut i32) -> i32;
        pub fn volc_watch_stop();
        pub fn volc_own_start(cb: EventFn, frame: FrameFn, user: *mut c_void) -> i32;
        pub fn volc_own_key_frame(sdk_rc: *mut i32) -> i32;
        pub fn volc_own_stop();
    }
}
