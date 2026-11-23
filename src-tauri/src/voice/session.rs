use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};

use super::event::{Phase, VoiceEvent};
#[cfg(any(test, feature = "test-media"))]
use super::prefs::Fault;
use super::prefs::{Ctl, MicPrefs, Prefs, Sink};
use crate::audio::capture::Source;
use crate::audio::output;
use crate::error::{AppError, AppResult};
use crate::platform::Platform;

pub const LEAVE_TIMEOUT: Duration = Duration::from_secs(3);

pub struct VoiceSession {
    ctl: mpsc::UnboundedSender<Ctl>,
    done: tauri::async_runtime::JoinHandle<()>,
    ended: tokio::sync::watch::Receiver<bool>,
    rebuilt: tokio::sync::watch::Receiver<(u64, bool)>,
    pub platform: Platform,
    pub channel_id: String,
    pub generation: u64,
}

#[derive(Clone)]
pub struct VoiceEnded(tokio::sync::watch::Receiver<bool>);

impl VoiceEnded {
    pub async fn wait(mut self) {
        let _ = self.0.wait_for(|e| *e).await;
    }
}

#[must_use]
pub fn count_rebuilds(sink: Sink) -> (Sink, tokio::sync::watch::Receiver<(u64, bool)>) {
    let (tx, rx) = tokio::sync::watch::channel((0u64, false));
    let wrapped: Sink = Arc::new(move |e: VoiceEvent| {
        if let VoiceEvent::State { phase, .. } = &e {
            match phase {
                Phase::Reconnecting => tx.send_if_modified(|s| !std::mem::replace(&mut s.1, true)),
                Phase::Connected => tx.send_if_modified(|s| {
                    let was = std::mem::replace(&mut s.1, false);
                    s.0 += u64::from(was);
                    was
                }),
                Phase::Disconnected => tx.send_if_modified(|s| std::mem::replace(&mut s.1, false)),
                Phase::Connecting => false,
            };
        }
        sink(e);
    });
    (wrapped, rx)
}

impl VoiceSession {
    #[must_use]
    pub fn spawn<F, Fut>(
        platform: Platform,
        channel_id: String,
        generation: u64,
        sink: Sink,
        mic: MicPrefs,
        driver: F,
    ) -> Self
    where
        F: FnOnce(mpsc::UnboundedReceiver<Ctl>, Sink, Prefs) -> Fut,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let (ctl, rx) = mpsc::unbounded_channel();
        let prefs = Arc::new(Mutex::new(mic));
        let (ended_tx, ended) = tokio::sync::watch::channel(false);
        let (sink, rebuilt) = count_rebuilds(sink);
        let task = driver(rx, sink, prefs);
        let done = tauri::async_runtime::spawn(async move {
            task.await;
            let _ = ended_tx.send(true);
        });
        Self {
            ctl,
            done,
            ended,
            rebuilt,
            platform,
            channel_id,
            generation,
        }
    }

    #[must_use]
    pub fn ended(&self) -> VoiceEnded {
        VoiceEnded(self.ended.clone())
    }

    #[must_use]
    pub fn rebuilt(&self) -> tokio::sync::watch::Receiver<(u64, bool)> {
        self.rebuilt.clone()
    }

    pub async fn leave(self) {
        let _ = self.ctl.send(Ctl::Leave);
        let abort = self.done.inner().abort_handle();
        if tokio::time::timeout(LEAVE_TIMEOUT, self.done)
            .await
            .is_err()
        {
            log::warn!("语音会话释放超时，已中止。");
            abort.abort();
        }
    }

    /// # Errors
    ///
    /// 会话已结束或服务端拒绝时返回错误。
    pub async fn pause(&self, paused: bool) -> AppResult<()> {
        self.control().pause(paused).await
    }

    #[must_use]
    pub fn control(&self) -> VoiceControl {
        VoiceControl(self.ctl.clone())
    }

    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.done.inner().is_finished()
    }
}

#[derive(Clone)]
pub struct VoiceControl(mpsc::UnboundedSender<Ctl>);

impl VoiceControl {
    /// # Errors
    ///
    /// 会话已结束或服务端拒绝时返回错误。
    pub async fn pause(&self, paused: bool) -> AppResult<()> {
        let (tx, rx) = oneshot::channel();
        self.0
            .send(Ctl::Mute(paused, tx))
            .map_err(|_| AppError::Other("语音已断开".into()))?;
        rx.await.map_err(|_| AppError::Other("语音已断开".into()))?
    }

    pub fn set_source(&self, source: Source) {
        let _ = self.0.send(Ctl::Source(source));
    }

    /// # Errors
    ///
    /// 会话已结束或服务端拒绝时返回错误。
    pub async fn deafen(&self, on: bool) -> AppResult<()> {
        let (tx, rx) = oneshot::channel();
        self.0
            .send(Ctl::Deafen(on, tx))
            .map_err(|_| AppError::Other("语音已断开".into()))?;
        rx.await.map_err(|_| AppError::Other("语音已断开".into()))?
    }

    pub fn set_output(&self, sink: output::Sink) {
        let _ = self.0.send(Ctl::Output(sink));
    }

    pub fn set_volume(&self, peer: String, percent: u16) {
        let _ = self.0.send(Ctl::Volume(peer, percent));
    }

    pub fn set_peer_denoise(&self, peer: String, on: bool) {
        let _ = self.0.send(Ctl::PeerDenoise(peer, on));
    }

    pub fn set_master(&self, percent: u16) {
        let _ = self.0.send(Ctl::Master(percent));
    }

    pub fn wake(&self) {
        let _ = self.0.send(Ctl::Wake);
    }

    #[cfg(any(test, feature = "test-media"))]
    pub fn inject(&self, fault: Fault) {
        let _ = self.0.send(Ctl::Fault(fault));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::event::EndReason;

    #[test]
    fn count_rebuilds_tracks_reconnecting_to_connected() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = seen.clone();
        let (sink, rx) = count_rebuilds(Arc::new(move |e| s.lock().unwrap().push(e)));
        assert_eq!(*rx.borrow(), (0, false));
        sink(VoiceEvent::state(Phase::Connecting, None, None));
        assert_eq!(*rx.borrow(), (0, false));
        sink(VoiceEvent::state(Phase::Connected, None, None));
        assert_eq!(*rx.borrow(), (0, false));
        sink(VoiceEvent::state(Phase::Reconnecting, None, None));
        assert_eq!(*rx.borrow(), (0, true));
        sink(VoiceEvent::state(Phase::Connected, None, None));
        assert_eq!(*rx.borrow(), (1, false));
        sink(VoiceEvent::state(Phase::Reconnecting, None, None));
        assert_eq!(*rx.borrow(), (1, true));
        sink(VoiceEvent::state(
            Phase::Disconnected,
            Some(EndReason::Lost),
            None,
        ));
        assert_eq!(*rx.borrow(), (1, false));
        assert_eq!(seen.lock().unwrap().len(), 6);
    }

    #[tokio::test]
    async fn spawn_routes_controls_platform_and_ended_signal() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let e = events.clone();
        let sink: Sink = Arc::new(move |ev| e.lock().unwrap().push(ev));
        let session = VoiceSession::spawn(
            Platform::Oopz,
            "ch-1".into(),
            42,
            sink,
            MicPrefs::default(),
            |mut ctl, sink, _prefs| async move {
                sink(VoiceEvent::state(Phase::Connected, None, None));
                while let Some(c) = ctl.recv().await {
                    match c {
                        Ctl::Mute(_, tx) | Ctl::Deafen(_, tx) => {
                            let _ = tx.send(Ok(()));
                        }
                        Ctl::Leave => break,
                        _ => {}
                    }
                }
                sink(VoiceEvent::state(
                    Phase::Disconnected,
                    Some(EndReason::Left),
                    None,
                ));
            },
        );
        assert_eq!(session.platform, Platform::Oopz);
        assert_eq!(session.channel_id, "ch-1");
        assert_eq!(session.generation, 42);
        let ended = session.ended();
        session.pause(true).await.unwrap();
        session.control().deafen(true).await.unwrap();
        session.leave().await;
        tokio::time::timeout(Duration::from_secs(1), ended.wait())
            .await
            .unwrap();
        assert_eq!(events.lock().unwrap().len(), 2);
    }
}
