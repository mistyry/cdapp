use std::sync::mpsc::{SyncSender, sync_channel};

use tokio::sync::mpsc;

use super::super::bridge::Frame;
use super::FrameSink;

const QUEUE: usize = 60;
pub(super) const GOP_LIMIT: usize = 16 << 20;

pub(super) fn pack(f: &Frame<'_>) -> Vec<u8> {
    let mut out = Vec::with_capacity(14 + f.data.len());
    out.push(u8::from(f.key));
    out.push(u8::try_from(f.codec).unwrap_or(0));
    out.extend_from_slice(&u16::try_from(f.width).unwrap_or(0).to_le_bytes());
    out.extend_from_slice(&u16::try_from(f.height).unwrap_or(0).to_le_bytes());
    out.extend_from_slice(&f.ts_us.to_le_bytes());
    out.extend_from_slice(f.data);
    out
}

#[derive(Default)]
pub(super) struct Gop {
    pub(super) frames: Vec<Vec<u8>>,
    pub(super) bytes: usize,
    pub(super) broken: bool,
}

impl Gop {
    pub(super) fn push(&mut self, msg: &[u8], limit: usize) {
        let key = msg.first() == Some(&1);
        if key {
            self.clear();
            self.broken = false;
        } else if self.frames.is_empty() {
            return;
        }
        if self.bytes + msg.len() > limit {
            log::warn!(
                "自看画面缓存超过上限 {limit} 字节，已清空 {} 帧",
                self.frames.len()
            );
            self.clear();
            self.broken = true;
            return;
        }
        self.bytes += msg.len();
        self.frames.push(msg.to_vec());
    }

    fn clear(&mut self) {
        self.frames.clear();
        self.bytes = 0;
    }

    pub(super) fn complete(&self) -> bool {
        !self.frames.is_empty() && !self.broken
    }
}

struct Outlet {
    sink: FrameSink,
    gop: Gop,
    cache: bool,
    backlog: Option<Vec<Vec<u8>>>,
}

#[derive(Clone)]
pub struct Frames(
    std::sync::Arc<std::sync::Mutex<Outlet>>,
    std::sync::Arc<std::sync::Mutex<()>>,
);

impl Frames {
    #[must_use]
    pub fn new(sink: FrameSink) -> Self {
        Self(
            std::sync::Arc::new(std::sync::Mutex::new(Outlet {
                sink,
                gop: Gop::default(),
                cache: false,
                backlog: None,
            })),
            std::sync::Arc::default(),
        )
    }

    pub(super) fn cache(&self, on: bool) {
        if let Ok(mut o) = self.0.lock() {
            o.cache = on;
            o.gop.clear();
            o.gop.broken = false;
        }
    }

    pub(super) fn replace(&self, sink: FrameSink) -> bool {
        let Ok(_swap) = self.1.lock() else {
            return false;
        };
        let (mut batch, complete) = {
            let Ok(mut o) = self.0.lock() else {
                return false;
            };
            if !o.cache {
                o.sink = sink;
                return false;
            }
            o.backlog = Some(Vec::new());
            (o.gop.frames.clone(), o.gop.complete())
        };
        let begin = std::time::Instant::now();
        let mut sent = 0usize;
        let (delivered, whole) = loop {
            let mut ok = true;
            for m in batch {
                if sink(m).is_err() {
                    ok = false;
                    break;
                }
                sent += 1;
            }
            let Ok(mut o) = self.0.lock() else {
                return false;
            };
            let pending = o.backlog.take().unwrap_or_default();
            if !ok || pending.is_empty() {
                o.sink = sink;
                break (ok, complete && ok);
            }
            o.backlog = Some(Vec::new());
            batch = pending;
        };
        log::info!(
            "已向新窗口重放 {sent} 帧，耗时 {} 毫秒，缓存{}",
            begin.elapsed().as_millis(),
            if complete { "完整" } else { "不完整" }
        );
        if !delivered {
            log::warn!("重放画面未能全部送达新窗口");
        }
        whole
    }

    pub(super) fn send(&self, msg: Vec<u8>) -> Result<(), String> {
        let mut o = self.0.lock().map_err(|e| e.to_string())?;
        if o.cache {
            o.gop.push(&msg, GOP_LIMIT);
        }
        if let Some(b) = o.backlog.as_mut() {
            b.push(msg);
            return Ok(());
        }
        (o.sink)(msg)
    }
}

pub(super) struct Gate {
    waiting_key: std::sync::atomic::AtomicBool,
    want_frame: std::sync::atomic::AtomicBool,
}

impl Gate {
    pub(super) fn new() -> Self {
        Self {
            waiting_key: std::sync::atomic::AtomicBool::new(true),
            want_frame: std::sync::atomic::AtomicBool::new(false),
        }
    }

    pub(super) fn need_key(&self) {
        self.waiting_key
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub(super) fn want_frame(&self, on: bool) {
        self.want_frame
            .store(on, std::sync::atomic::Ordering::Relaxed);
    }

    pub(super) fn waiting(&self) -> bool {
        self.waiting_key.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(super) fn pass(&self, key: bool) -> (bool, bool) {
        use std::sync::atomic::Ordering;
        if self.waiting_key.load(Ordering::Relaxed) {
            if !key {
                return (false, false);
            }
            self.waiting_key.store(false, Ordering::Relaxed);
        }
        (true, self.want_frame.swap(false, Ordering::Relaxed))
    }
}

pub(super) fn forwarder(
    frames: Frames,
    need_key: mpsc::UnboundedSender<()>,
) -> (SyncSender<Vec<u8>>, std::thread::JoinHandle<()>) {
    let (tx, rx) = sync_channel::<Vec<u8>>(QUEUE);
    let handle = std::thread::spawn(move || {
        let mut failing = false;
        for msg in rx {
            match frames.send(msg) {
                Ok(()) => failing = false,
                Err(e) => {
                    if !failing {
                        log::warn!("屏幕共享画面发送失败：{e}");
                        failing = true;
                    }
                    let _ = need_key.send(());
                }
            }
        }
    });
    (tx, handle)
}
