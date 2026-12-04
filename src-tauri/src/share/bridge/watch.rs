use std::ffi::{CStr, c_char, c_void};

use tokio::sync::mpsc::UnboundedSender;

use cdapp_rtc_bridge::RawWatch;
use cdapp_rtc_bridge::agora::ffi as agora_ffi;
use cdapp_rtc_bridge::volc::ffi as volc_ffi;

use super::Vendor;
use super::types::{BridgeError, check, cstr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchEvent {
    RoomState(i32),
    PeersReset,
    Published,
    Unpublished(i32),
    TokenWillExpire,
    Stats {
        kbps: i32,
        width: i32,
        height: i32,
        stalls: i32,
    },
    Volume {
        raw: i32,
        volume: i32,
        why: i32,
    },
    Ended,
    Paused(bool),
    PeerJoined(String),
    PeerLeft(String),
    DataStream {
        uid: u32,
        data: Vec<u8>,
    },
}

pub(super) fn watch_event(kind: i32, a: i32, b: i32, c: i32, d: i32) -> Option<WatchEvent> {
    Some(match kind {
        1 => WatchEvent::RoomState(a),
        2 if a != 0 => WatchEvent::Published,
        2 => WatchEvent::Unpublished(b),
        3 => WatchEvent::TokenWillExpire,
        4 => WatchEvent::Stats {
            kbps: a,
            width: b,
            height: c,
            stalls: d,
        },
        5 => WatchEvent::Volume {
            raw: a,
            volume: b,
            why: c,
        },
        6 => WatchEvent::Ended,
        7 => WatchEvent::Paused(a != 0),
        8 => WatchEvent::PeersReset,
        _ => return None,
    })
}

pub struct Frame<'a> {
    pub data: &'a [u8],
    pub codec: i32,
    pub key: bool,
    pub width: u32,
    pub height: u32,
    pub ts_us: i64,
}

pub struct WatchSink {
    pub events: UnboundedSender<WatchEvent>,
    pub frame: Box<dyn Fn(&Frame<'_>) + Send + Sync>,
}

unsafe extern "C" fn on_watch_event(user: *mut c_void, kind: i32, a: i32, b: i32, c: i32, d: i32) {
    if user.is_null() {
        return;
    }
    let sink = unsafe { &*user.cast::<WatchSink>() };
    if let Some(e) = watch_event(kind, a, b, c, d) {
        let _ = sink.events.send(e);
    }
}

unsafe extern "C" fn on_watch_peer(user: *mut c_void, joined: i32, uid: *const c_char) {
    if user.is_null() || uid.is_null() {
        return;
    }
    let s = unsafe { CStr::from_ptr(uid) }
        .to_string_lossy()
        .into_owned();
    if s.is_empty() {
        return;
    }
    let sink = unsafe { &*user.cast::<WatchSink>() };
    let ev = if joined != 0 {
        WatchEvent::PeerJoined(s)
    } else {
        WatchEvent::PeerLeft(s)
    };
    let _ = sink.events.send(ev);
}

unsafe extern "C" fn on_watch_data(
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
    let sink = unsafe { &*user.cast::<WatchSink>() };
    let bytes = unsafe { std::slice::from_raw_parts(data, n) }.to_vec();
    let _ = sink
        .events
        .send(WatchEvent::DataStream { uid, data: bytes });
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn on_watch_frame(
    user: *mut c_void,
    data: *const u8,
    size: i32,
    codec: i32,
    key: i32,
    width: i32,
    height: i32,
    ts_us: i64,
) {
    if data.is_null() || size <= 0 {
        return;
    }
    let (sink, data) = unsafe {
        (
            &*user.cast::<WatchSink>(),
            std::slice::from_raw_parts(data, size.cast_unsigned() as usize),
        )
    };
    (sink.frame)(&Frame {
        data,
        codec,
        key: key != 0,
        width: width.max(0).cast_unsigned(),
        height: height.max(0).cast_unsigned(),
        ts_us,
    });
}

pub struct WatchParams<'a> {
    pub app_id: &'a str,
    pub room: &'a str,
    pub uid: &'a str,
    pub token: &'a str,
    pub liver: &'a str,
    pub volume: u16,
}

pub struct Watch {
    sink: *mut WatchSink,
    vendor: Vendor,
    own: bool,
}

unsafe impl Send for Watch {}

impl Watch {
    #[allow(clippy::missing_errors_doc)]
    pub fn start(
        vendor: Vendor,
        p: &WatchParams<'_>,
        sink: WatchSink,
    ) -> Result<Self, BridgeError> {
        let (app_id, room, uid, token, liver) = (
            cstr(p.app_id)?,
            cstr(p.room)?,
            cstr(p.uid)?,
            cstr(p.token)?,
            cstr(p.liver)?,
        );
        let raw = RawWatch {
            app_id: app_id.as_ptr(),
            room: room.as_ptr(),
            uid: uid.as_ptr(),
            token: token.as_ptr(),
            liver: liver.as_ptr(),
            volume: i32::from(p.volume),
        };
        let sink = Box::into_raw(Box::new(sink));
        let mut sdk = 0i32;
        let rc = unsafe {
            match vendor {
                Vendor::Volc => volc_ffi::volc_watch_start(
                    &raw const raw,
                    on_watch_event,
                    on_watch_frame,
                    Some(on_watch_peer),
                    sink.cast(),
                    &raw mut sdk,
                ),
                Vendor::Agora => agora_ffi::agora_watch_start(
                    &raw const raw,
                    on_watch_event,
                    on_watch_frame,
                    Some(on_watch_peer),
                    Some(on_watch_data),
                    sink.cast(),
                    &raw mut sdk,
                ),
            }
        };
        if let Err(e) = check(rc, sdk) {
            drop(unsafe { Box::from_raw(sink) });
            return Err(e);
        }
        Ok(Self {
            sink,
            vendor,
            own: false,
        })
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn own(vendor: Vendor, sink: WatchSink) -> Result<Self, BridgeError> {
        let sink = Box::into_raw(Box::new(sink));
        let mut sdk = 0i32;
        let rc = unsafe {
            match vendor {
                Vendor::Volc => {
                    volc_ffi::volc_own_start(on_watch_event, on_watch_frame, sink.cast())
                }
                Vendor::Agora => agora_ffi::agora_own_start(
                    on_watch_event,
                    on_watch_frame,
                    sink.cast(),
                    &raw mut sdk,
                ),
            }
        };
        if let Err(e) = check(rc, sdk) {
            drop(unsafe { Box::from_raw(sink) });
            return Err(e);
        }
        Ok(Self {
            sink,
            vendor,
            own: true,
        })
    }

    #[must_use]
    pub fn vendor(&self) -> Vendor {
        self.vendor
    }

    #[must_use]
    pub fn is_own(&self) -> bool {
        self.own
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn subscribe(&self) -> Result<(), BridgeError> {
        if self.vendor == Vendor::Agora || self.own {
            return Ok(());
        }
        let mut sdk = 0i32;
        check(unsafe { volc_ffi::volc_watch_subscribe(&raw mut sdk) }, sdk)
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn key_frame(&self) -> Result<(), BridgeError> {
        let mut sdk = 0i32;
        let rc = unsafe {
            match (self.own, self.vendor) {
                (true, Vendor::Volc) => volc_ffi::volc_own_key_frame(&raw mut sdk),
                (true, Vendor::Agora) => agora_ffi::agora_own_key_frame(),
                (false, Vendor::Volc) => volc_ffi::volc_watch_key_frame(&raw mut sdk),
                (false, Vendor::Agora) => agora_ffi::agora_watch_rejoin(&raw mut sdk),
            }
        };
        check(rc, sdk)
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn token(&self, token: &str) -> Result<(), BridgeError> {
        if self.own {
            return Ok(());
        }
        let t = cstr(token)?;
        let mut sdk = 0i32;
        let rc = unsafe {
            match self.vendor {
                Vendor::Volc => volc_ffi::volc_watch_token(t.as_ptr(), &raw mut sdk),
                Vendor::Agora => agora_ffi::agora_watch_token(t.as_ptr(), &raw mut sdk),
            }
        };
        check(rc, sdk)
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn volume(&self, percent: u16) -> Result<(), BridgeError> {
        if self.own {
            return Ok(());
        }
        let mut sdk = 0i32;
        let v = i32::from(percent);
        let rc = unsafe {
            match self.vendor {
                Vendor::Volc => volc_ffi::volc_watch_volume(v, &raw mut sdk),
                Vendor::Agora => agora_ffi::agora_watch_volume(v, &raw mut sdk),
            }
        };
        check(rc, sdk)
    }

    #[allow(clippy::missing_errors_doc)]
    pub fn send_data(&self, data: &[u8]) -> Result<(), BridgeError> {
        if self.own || self.vendor != Vendor::Agora {
            return Err(BridgeError::State);
        }
        let len = i32::try_from(data.len()).map_err(|_| BridgeError::DataStream(-2))?;
        if len <= 0 {
            return Err(BridgeError::DataStream(-2));
        }
        let mut sdk = 0i32;
        let rc = unsafe { agora_ffi::agora_watch_send_data(data.as_ptr(), len, &raw mut sdk) };
        check(rc, sdk)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            match (self.own, self.vendor) {
                (true, Vendor::Volc) => volc_ffi::volc_own_stop(),
                (true, Vendor::Agora) => agora_ffi::agora_own_stop(),
                (false, Vendor::Volc) => volc_ffi::volc_watch_stop(),
                (false, Vendor::Agora) => agora_ffi::agora_watch_stop(),
            }
        };
        drop(unsafe { Box::from_raw(self.sink) });
    }
}
