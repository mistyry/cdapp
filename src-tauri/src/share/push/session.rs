use std::sync::Arc;

use tokio::sync::{mpsc, oneshot};

use super::super::signaling::{ShareSignaling, Tier};
use super::driver::{Push, stop_remote};
use super::runner::run;
use super::{Control, Rebuilt, Request, ShareEvent, Sink, VoiceEnded};
use crate::error::{AppError, AppResult};

pub struct Session {
    pub(super) stop: Option<oneshot::Sender<()>>,
    pub(super) control: mpsc::UnboundedSender<Control>,
    pub(super) done: tauri::async_runtime::JoinHandle<()>,
    pub channel_id: String,
    pub generation: u64,
}

impl Session {
    #[must_use]
    pub fn start(
        signaling: Arc<dyn ShareSignaling>,
        mut req: Request,
        generation: u64,
        sink: Sink,
        voice: VoiceEnded,
        rebuilt: Rebuilt,
    ) -> Self {
        let (stop, stop_rx) = oneshot::channel();
        let (control, control_rx) = mpsc::unbounded_channel();
        let channel_id = req.channel_id.clone();
        let done = tauri::async_runtime::spawn(async move {
            let mut push = Push::default();
            let r = run(
                signaling.as_ref(),
                &mut req,
                stop_rx,
                control_rx,
                &sink,
                voice,
                rebuilt,
                &mut push,
            )
            .await;
            stop_remote(signaling.as_ref(), &req, &mut push).await;
            let message = r.err().map(|e| {
                log::warn!("屏幕共享结束：{e}");
                e.to_string()
            });
            sink(ShareEvent::Ended { message });
        });
        Self {
            stop: Some(stop),
            control,
            done,
            channel_id,
            generation,
        }
    }

    #[allow(clippy::missing_errors_doc)]
    pub async fn update(&self, tier: Tier) -> AppResult<()> {
        self.update_request(tier)?
            .await
            .map_err(|_| AppError::Other("推流已结束".into()))?
    }

    pub(crate) fn update_request(&self, tier: Tier) -> AppResult<oneshot::Receiver<AppResult<()>>> {
        let (tx, rx) = oneshot::channel();
        self.control
            .send(Control::Update(tier, tx))
            .map_err(|_| AppError::Other("推流已结束".into()))?;
        Ok(rx)
    }

    #[cfg(any(test, feature = "test-media"))]
    #[allow(clippy::missing_errors_doc)]
    pub async fn renew(&self) -> AppResult<()> {
        let (tx, rx) = oneshot::channel();
        self.control
            .send(Control::Renew(tx))
            .map_err(|_| AppError::Other("推流已结束".into()))?;
        rx.await.map_err(|_| AppError::Other("推流已结束".into()))?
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
