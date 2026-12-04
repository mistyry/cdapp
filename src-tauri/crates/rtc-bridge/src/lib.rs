#[cfg(windows)]
pub mod agora;
#[cfg(windows)]
pub mod volc;

#[cfg(windows)]
mod ffi_types {
    use std::ffi::{c_char, c_void};

    pub const NAME_LEN: usize = 256;

    #[repr(C)]
    pub struct RawSource {
        pub kind: i32,
        pub id: u64,
        pub pid: i32,
        pub primary: i32,
        pub x: i32,
        pub y: i32,
        pub width: i32,
        pub height: i32,
        pub name: [c_char; NAME_LEN],
        pub application: [c_char; NAME_LEN],
    }

    #[repr(C)]
    pub struct RawLive {
        pub app_id: *const c_char,
        pub room: *const c_char,
        pub uid: *const c_char,
        pub token: *const c_char,
        pub source_kind: i32,
        pub source_id: u64,
        pub width: i32,
        pub height: i32,
        pub frame_rate: i32,
        pub max_kbps: i32,
        pub audio: i32,
    }

    #[repr(C)]
    pub struct RawWatch {
        pub app_id: *const c_char,
        pub room: *const c_char,
        pub uid: *const c_char,
        pub token: *const c_char,
        pub liver: *const c_char,
        pub volume: i32,
    }

    pub type EventFn = unsafe extern "C" fn(*mut c_void, i32, i32, i32, i32, i32);
    pub type FrameFn = unsafe extern "C" fn(*mut c_void, *const u8, i32, i32, i32, i32, i32, i64);
    pub type PeerFn = unsafe extern "C" fn(*mut c_void, i32, *const c_char);
}

#[cfg(windows)]
pub use ffi_types::{EventFn, FrameFn, NAME_LEN, PeerFn, RawLive, RawSource, RawWatch};
