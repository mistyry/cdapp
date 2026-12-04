use std::ffi::{CStr, c_char, c_void};

use tokio::sync::mpsc::UnboundedSender;

use cdapp_rtc_bridge::RawLive;
use cdapp_rtc_bridge::agora::ffi as agora_ffi;
use cdapp_rtc_bridge::volc::ffi as volc_ffi;

use super::Vendor;
use super::types::{BridgeError, SourceKind, check, cstr, int};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    RoomState(i32),
    FirstFrame {
        width: u32,
        height: u32,
    },
    SizeChanged {
        width: u32,
        height: u32,
    },
    TokenWillExpire,
    Stats {
        kbps: i32,
        fps: i32,
        width: i32,
        height: i32,
    },
    Error(i32),
    VideoState {
        state: i32,
        error: i32,
    },
    SourceGone,
    Paused(bool),
    PeerJoined(String),
    PeerLeft(String),
    DataStream {
        uid: u32,
        data: Vec<u8>,
    },
}

pub(super) fn event(kind: i32, a: i32, b: i32, c: i32, d: i32) -> Option<Event> {
    let size = |w: i32, h: i32| (w.max(0).cast_unsigned(), h.max(0).cast_unsigned());
    Some(match kind {
        1 => Event::RoomState(a),
        2 => {
            let (width, height) = size(a, b);
            Event::FirstFrame { width, height }
        }
        3 => {
            let (width, height) = size(a, b);
            Event::SizeChanged { width, height }
        }
        4 => Event::TokenWillExpire,
        5 => Event::Stats {
            kbps: a,
            fps: b,
            width: c,
            height: d,
        },
        6 => Event::Error(a),
        7 => Event::VideoState { state: a, error: b },
        8 => Event::SourceGone,
        9 => Event::Paused(a != 0),
        _ => return None,
    })
}

unsafe extern "C" fn on_event(user: *mut c_void, kind: i32, a: i32, b: i32, c: i32, d: i32) {
    if user.is_null() {
        return;
    }
    let tx = unsafe { &*user.cast::<UnboundedSender<Event>>() };
    if let Some(e) = event(kind, a, b, c, d) {
        let _ = tx.send(e);
    }
}

unsafe extern "C" fn on_peer(user: *mut c_void, joined: i32, uid: *const c_char) {
    if user.is_null() || uid.is_null() {
        return;
    }
    let s = unsafe { CStr::from_ptr(uid) }
        .to_string_lossy()
        .into_owned();
    if s.is_empty() {
        return;
    }
    let tx = unsafe { &*user.cast::<UnboundedSender<Event>>() };
    let ev = if joined != 0 {
        Event::PeerJoined(s)
    } else {
        Event::PeerLeft(s)
    };
    let _ = tx.send(ev);
}

unsafe extern "C" fn on_data(
    user: *mut c_void,
    uid: u32,
    _stream_id: i32,
    data: *const u8,
    len: i32,
) {
    if user.is_null() || data.is_null() || len <= 0 {
        return;
    }
    let n = usize::try_from(len).unwrap_or(0);
    if n == 0 {
        return;
    }
    let tx = unsafe { &*user.cast::<UnboundedSender<Event>>() };
    let bytes = unsafe { std::slice::from_raw_parts(data, n) }.to_vec();
    let _ = tx.send(Event::DataStream { uid, data: bytes });
}

pub struct LiveParams<'a> {
    pub app_id: &'a str,
    pub room: &'a str,
    pub uid: &'a str,
    pub token: &'a str,
    pub source_kind: SourceKind,
    pub source_id: u64,
    pub width: u32,
    pub height: u32,
    pub frame_rate: u32,
    pub max_kbps: u32,
    pub audio: bool,
}

pub struct Live {
    sender: *mut UnboundedSender<Event>,
    vendor: Vendor,
}

unsafe impl Send for Live {}

impl Live {
    #[allow(clippy::missing_errors_doc)]
    pub fn start(
        vendor: Vendor,
        p: &LiveParams<'_>,
        events: UnboundedSender<Event>,
    ) -> Result<Self, BridgeError> {
        let (app_id, room, uid, token) =
            (cstr(p.app_id)?, cstr(p.room)?, cstr(p.uid)?, cstr(p.token)?);
        let raw = RawLive {
            app_id: app_id.as_ptr(),
            room: room.as_ptr(),
            uid: uid.as_ptr(),
            token: token.as_ptr(),
            source_kind: p.source_kind.raw(),
            source_id: p.source_id,
            width: int(p.width),
            height: int(p.height),
            frame_rate: int(p.frame_rate),
            max_kbps: int(p.max_kbps),
            audio: i32::from(p.audio),
        };
        let sender = Box::into_raw(Box::new(events));
        let mut sdk = 0i32;
        let rc = unsafe {
            match vendor {
                Vendor::Volc => volc_ffi::volc_live_start(
                    &raw const raw,
                    on_event,
                    Some(on_peer),
                    sender.cast(),
                    &raw mut sdk,
                ),
                Vendor::Agora => agora_ffi::agora_live_start(
                    &raw const raw,
                    on_event,
                    Some(on_peer),
                    Some(on_data),
                    sender.cast(),
                    &raw mut sdk,
                ),
            }
        };
        if let Err(e) = check(rc, sdk) {
            drop(unsafe { Box::from_raw(sender) });
            return Err(e);
        }
        Ok(Self { sender, vendor })
    }

    #[must_use]
    pub fn vendor(&self) -> Vendor {
        self.vendor
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn publish(&self) -> Result<(), BridgeError> {
        let mut sdk = 0i32;
        let rc = unsafe {
            match self.vendor {
                Vendor::Volc => volc_ffi::volc_publish(&raw mut sdk),
                Vendor::Agora => agora_ffi::agora_publish(&raw mut sdk),
            }
        };
        check(rc, sdk)
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn encoder(
        &self,
        width: u32,
        height: u32,
        frame_rate: u32,
        max_kbps: u32,
    ) -> Result<(), BridgeError> {
        let mut sdk = 0i32;
        let f = match self.vendor {
            Vendor::Volc => volc_ffi::volc_encoder,
            Vendor::Agora => agora_ffi::agora_encoder,
        };
        let rc = unsafe {
            f(
                int(width),
                int(height),
                int(frame_rate),
                int(max_kbps),
                &raw mut sdk,
            )
        };
        check(rc, sdk)
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn token(&self, token: &str) -> Result<(), BridgeError> {
        let t = cstr(token)?;
        let mut sdk = 0i32;
        let rc = unsafe {
            match self.vendor {
                Vendor::Volc => volc_ffi::volc_token(t.as_ptr(), &raw mut sdk),
                Vendor::Agora => agora_ffi::agora_token(t.as_ptr(), &raw mut sdk),
            }
        };
        check(rc, sdk)
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn pause(&self, paused: bool) -> Result<(), BridgeError> {
        let mut sdk = 0i32;
        let p = i32::from(paused);
        let rc = unsafe {
            match self.vendor {
                Vendor::Volc => volc_ffi::volc_pause(p, &raw mut sdk),
                Vendor::Agora => agora_ffi::agora_pause(p, &raw mut sdk),
            }
        };
        check(rc, sdk)
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn send_data(&self, data: &[u8]) -> Result<(), BridgeError> {
        if self.vendor != Vendor::Agora {
            return Err(BridgeError::State);
        }
        let len = i32::try_from(data.len()).map_err(|_| BridgeError::DataStream(-2))?;
        if len <= 0 {
            return Err(BridgeError::DataStream(-2));
        }
        let mut sdk = 0i32;
        let rc = unsafe { agora_ffi::agora_live_send_data(data.as_ptr(), len, &raw mut sdk) };
        check(rc, sdk)
    }
}

#[allow(clippy::missing_errors_doc)]
pub fn push_audio(vendor: Vendor, pcm: &[i16]) -> Result<(), BridgeError> {
    let frames = i32::try_from(pcm.len() / 2).unwrap_or(0);
    let mut sdk = 0i32;
    let rc = unsafe {
        match vendor {
            Vendor::Volc => volc_ffi::volc_push_audio(pcm.as_ptr(), frames, &raw mut sdk),
            Vendor::Agora => agora_ffi::agora_push_audio(pcm.as_ptr(), frames, &raw mut sdk),
        }
    };
    check(rc, sdk)
}

impl Drop for Live {
    fn drop(&mut self) {
        unsafe {
            match self.vendor {
                Vendor::Volc => volc_ffi::volc_live_stop(),
                Vendor::Agora => agora_ffi::agora_live_stop(),
            }
        };
        drop(unsafe { Box::from_raw(self.sender) });
    }
}
