use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use bytes::Bytes;
use tokio::sync::{mpsc, oneshot};

use super::denoise::Denoise;
use super::dsp::{Gain, RATE};
use super::mic::MicStatus;

mod chain;
mod device;
mod pump;
#[cfg(any(test, feature = "test-media"))]
mod synthetic;
#[cfg(test)]
mod tests;

pub(crate) use self::device::RESTORE_PROBE;
pub use self::device::{InputDevice, input_devices};
pub use self::pump::encoder;

use self::chain::Frames;
use self::device::run_device;
use self::pump::pump;
#[cfg(any(test, feature = "test-media"))]
use self::synthetic::{run_noisy, run_tone};

#[async_trait::async_trait]
pub trait OpusUplink: Send + Sync {
    #[allow(clippy::missing_errors_doc)]
    async fn write_opus(
        &self,
        frame: Bytes,
        duration: Duration,
        level: u8,
        skipped: u16,
    ) -> Result<(), String>;
}

pub trait PcmUplink: Send + Sync {
    #[allow(clippy::missing_errors_doc)]
    fn write_pcm(
        &self,
        pcm: &[i16],
        duration: Duration,
        level: u8,
        skipped: u16,
    ) -> Result<(), String>;
}

#[derive(Clone)]
pub enum AudioUplink {
    Opus(Arc<dyn OpusUplink>),
    Pcm(Arc<dyn PcmUplink>),
}

pub const QUEUE_FRAMES: usize = 5;
const ZERO_WINDOW: usize = RATE as usize * 3 / 2;
const METER_EVERY: u32 = 4;
const OPEN_TIMEOUT: Duration = Duration::from_secs(5);

static LIVE_THREADS: AtomicUsize = AtomicUsize::new(0);

#[must_use]
pub fn live_captures() -> usize {
    LIVE_THREADS.load(Ordering::SeqCst)
}

#[derive(Debug, Clone)]
pub struct Talk(Arc<AtomicBool>);

impl Default for Talk {
    fn default() -> Self {
        Self(Arc::new(AtomicBool::new(true)))
    }
}

impl Talk {
    #[must_use]
    pub fn open(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub fn set(&self, open: bool) {
        self.0.store(open, Ordering::Relaxed);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Device(Option<String>),
    #[cfg(any(test, feature = "test-media"))]
    Tone(f32),
    #[cfg(any(test, feature = "test-media"))]
    Marked(f32, f32),
    #[cfg(any(test, feature = "test-media"))]
    Noisy(f32),
}

#[cfg(any(test, feature = "test-media"))]
pub const MARK_PERIOD_MS: u64 = 2000;
#[cfg(any(test, feature = "test-media"))]
pub const MARK_MS: u64 = 120;
#[cfg(any(test, feature = "test-media"))]
pub const MARK_STEPS: u64 = 4;
#[cfg(any(test, feature = "test-media"))]
pub const MARK_STEP_HZ: f32 = 150.0;

#[cfg(any(test, feature = "test-media"))]
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn mark_freq(mark: f32, wall_ms: u64) -> f32 {
    mark + (wall_ms / MARK_PERIOD_MS % MARK_STEPS) as f32 * MARK_STEP_HZ
}

#[derive(Debug, Clone, PartialEq)]
pub enum CaptureEvent {
    Started {
        epoch: u64,
        device: String,
    },
    Failed {
        epoch: u64,
        status: MicStatus,
        message: String,
    },
    Level {
        epoch: u64,
        level: u8,
    },
}

pub struct Capture {
    stop: Arc<AtomicBool>,
    wake: std::sync::mpsc::Sender<()>,
    released: oneshot::Receiver<()>,
    sender: tauri::async_runtime::JoinHandle<u64>,
    frames: Frames,
    pub epoch: u64,
}

impl Capture {
    #[must_use]
    pub fn start(
        source: Source,
        gain: Gain,
        denoise: Denoise,
        uplink: AudioUplink,
        talk: Talk,
        epoch: u64,
        events: mpsc::UnboundedSender<CaptureEvent>,
    ) -> Self {
        let frames = Frames::new();
        let stop = Arc::new(AtomicBool::new(false));
        let (wake, wait) = std::sync::mpsc::channel();
        let (released_tx, released) = oneshot::channel();
        {
            let (frames, stop, tx) = (frames.clone(), stop.clone(), events.clone());
            let spawned = std::thread::Builder::new()
                .name("mic-capture".into())
                .spawn(move || {
                    LIVE_THREADS.fetch_add(1, Ordering::SeqCst);
                    match source {
                        #[cfg(any(test, feature = "test-media"))]
                        Source::Tone(freq) => {
                            run_tone(freq, None, &gain, &frames, &stop, &wait, epoch, &tx);
                        }
                        #[cfg(any(test, feature = "test-media"))]
                        Source::Marked(freq, mark) => {
                            run_tone(freq, Some(mark), &gain, &frames, &stop, &wait, epoch, &tx);
                        }
                        #[cfg(any(test, feature = "test-media"))]
                        Source::Noisy(freq) => {
                            run_noisy(freq, &gain, &denoise, &frames, &stop, &wait, epoch, &tx);
                        }
                        Source::Device(id) => {
                            run_device(
                                id.as_deref(),
                                &gain,
                                &denoise,
                                &frames,
                                &stop,
                                &wait,
                                epoch,
                                &tx,
                            );
                        }
                    }
                    LIVE_THREADS.fetch_sub(1, Ordering::SeqCst);
                    let _ = released_tx.send(());
                });
            if let Err(e) = spawned {
                let _ = events.send(CaptureEvent::Failed {
                    epoch,
                    status: MicStatus::Error,
                    message: format!("无法启动采集线程：{e}"),
                });
            }
        }
        let sender = tauri::async_runtime::spawn(pump(frames.clone(), uplink, talk, epoch, events));
        Self {
            stop,
            wake,
            released,
            sender,
            frames,
            epoch,
        }
    }

    #[cfg(test)]
    #[must_use]
    pub fn stuck() -> Self {
        let (wake, wait) = std::sync::mpsc::channel();
        let (released_tx, released) = oneshot::channel::<()>();
        std::mem::forget((wait, released_tx));
        Self {
            stop: Arc::new(AtomicBool::new(false)),
            wake,
            released,
            sender: tauri::async_runtime::spawn(async { 0 }),
            frames: Frames::new(),
            epoch: 0,
        }
    }

    pub async fn stop(self) -> u64 {
        let epoch = self.epoch;
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.wake.send(());
        if tokio::time::timeout(Duration::from_secs(2), self.released)
            .await
            .is_err()
        {
            log::warn!("采集线程未在时限内退出 epoch={epoch}");
        }
        self.sender.abort();
        let dropped = self.frames.dropped();
        log::info!("麦克风采集已停止 epoch={epoch} dropped={dropped}");
        dropped
    }
}
