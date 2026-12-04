use std::sync::Arc;

use serde::Serialize;
use tokio::sync::{mpsc, oneshot};

use super::signaling::{ShareSignaling, ViewerInfo};

mod frames;
mod pacing;
mod runner;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_signaling;
#[cfg(test)]
mod tests_viewers;
mod viewers;

pub use self::frames::Frames;

#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WatchState {
    Waiting,
    Playing,
    Stats {
        kbps: i32,
        width: i32,
        height: i32,
        stalls: i32,
    },
    Ended {
        message: Option<String>,
    },
    Paused {
        paused: bool,
    },
    Viewers {
        viewers: Vec<ViewerInfo>,
        limit: Option<u32>,
    },
}

pub type StateSink = std::sync::Arc<dyn Fn(WatchState) + Send + Sync>;
pub type FrameSink = Box<dyn Fn(Vec<u8>) -> Result<(), String> + Send>;

#[derive(Debug, Clone)]
pub struct Request {
    pub channel_id: String,
    pub user_id: String,
    pub liver: String,
    pub volume: u16,
}

impl Request {
    #[must_use]
    pub fn own(&self) -> bool {
        self.user_id == self.liver
    }
}

enum Control {
    KeyFrame,
    Redirected { complete: bool },
    Volume,
}

pub struct Session {
    stop: Option<oneshot::Sender<()>>,
    control: mpsc::UnboundedSender<Control>,
    done: tauri::async_runtime::JoinHandle<()>,
    frames: Frames,
    volume: Volume,
    pub liver: String,
    pub generation: u64,
}

type Volume = std::sync::Arc<std::sync::atomic::AtomicU16>;

impl Session {
    #[must_use]
    pub fn start(
        signaling: Arc<dyn ShareSignaling>,
        req: Request,
        generation: u64,
        state: StateSink,
        frames: FrameSink,
        voice: super::push::VoiceEnded,
        rebuilt: super::push::Rebuilt,
    ) -> Self {
        let (stop, stop_rx) = oneshot::channel();
        let (control, control_rx) = mpsc::unbounded_channel();
        let liver = req.liver.clone();
        let frames = Frames::new(frames);
        let out = frames.clone();
        let volume: Volume = std::sync::Arc::new(std::sync::atomic::AtomicU16::new(req.volume));
        let vol = volume.clone();
        let done = tauri::async_runtime::spawn(async move {
            let r = runner::run(
                &signaling, &req, stop_rx, control_rx, &state, out, &vol, voice, rebuilt,
            )
            .await;
            let message = r.err().map(|e| {
                log::warn!("观看屏幕共享结束：{e}");
                e.to_string()
            });
            state(WatchState::Ended { message });
        });
        Self {
            stop: Some(stop),
            control,
            done,
            frames,
            volume,
            liver,
            generation,
        }
    }

    pub fn set_volume(&self, percent: u16) {
        self.volume
            .store(percent, std::sync::atomic::Ordering::Relaxed);
        let _ = self.control.send(Control::Volume);
    }

    pub fn redirect(&self, sink: FrameSink) {
        let complete = self.frames.replace(sink);
        let _ = self.control.send(Control::Redirected { complete });
    }

    pub fn key_frame(&self) {
        let _ = self.control.send(Control::KeyFrame);
    }

    pub async fn stop(mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
        let _ = self.done.await;
    }

    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.done.inner().is_finished()
    }
}
