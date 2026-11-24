use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};

#[cfg(windows)]
pub(super) const VOICE_RETIRE_TIMEOUT: Duration = Duration::from_secs(2);

type VoiceNativeJob = Box<dyn FnOnce() + Send>;

struct VoiceNativePending<T> {
    result: Arc<Mutex<Option<T>>>,
    consumed: std::sync::mpsc::Sender<()>,
}

impl<T> VoiceNativePending<T> {
    fn take(self) -> Option<T> {
        let value = self.result.lock().ok()?.take();
        let _ = self.consumed.send(());
        value
    }
}

pub(super) struct VoiceNativeLane {
    tx: mpsc::UnboundedSender<VoiceNativeJob>,
}

impl VoiceNativeLane {
    pub(super) fn new() -> Self {
        let (tx, mut rx) = mpsc::unbounded_channel::<VoiceNativeJob>();
        tauri::async_runtime::spawn(async move {
            while let Some(job) = rx.recv().await {
                if let Err(error) = tauri::async_runtime::spawn_blocking(job).await {
                    log::warn!("OOPZ 原生语音任务失败：{error}");
                }
            }
        });
        Self { tx }
    }

    pub(super) async fn start<T: Send + 'static>(
        &self,
        init: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        let (tx, rx) = oneshot::channel();
        let job: VoiceNativeJob = Box::new(move || {
            if tx.is_closed() {
                return;
            }
            let result = Arc::new(Mutex::new(Some(init())));
            let (consumed, done) = std::sync::mpsc::channel();
            let _ = tx.send(VoiceNativePending {
                result: result.clone(),
                consumed,
            });
            let _ = done.recv();
            if let Ok(mut held) = result.lock() {
                drop(held.take());
            }
        });
        if self.tx.send(job).is_err() {
            return None;
        }
        rx.await.ok()?.take()
    }

    pub(super) async fn retire_wait(&self, value: impl Send + 'static, timeout: Duration) -> bool {
        let (done_tx, done_rx) = oneshot::channel::<()>();
        let job: VoiceNativeJob = Box::new(move || {
            drop(value);
            let _ = done_tx.send(());
        });
        if self.tx.send(job).is_err() {
            return false;
        }
        let ok = matches!(tokio::time::timeout(timeout, done_rx).await, Ok(Ok(())));
        if !ok {
            log::warn!("OOPZ Agora 语音释放超时，后续加入将在其完成后串行执行");
        }
        ok
    }
}

pub(super) async fn teardown_resources<R, E>(
    retire: R,
    capture: Option<crate::audio::capture::Capture>,
    playback: Option<crate::audio::output::Playback>,
    exit: E,
) where
    R: std::future::Future,
    E: std::future::Future,
{
    let _ = tokio::join!(
        retire,
        async {
            if let Some(c) = capture {
                let _ = c.stop().await;
            }
        },
        async {
            if let Some(p) = playback {
                p.stop().await;
            }
        },
        exit,
    );
}
