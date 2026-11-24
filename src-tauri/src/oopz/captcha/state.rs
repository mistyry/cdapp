use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Manager};
use tokio::sync::{Notify, oneshot};

use crate::error::{AppError, AppResult};

pub(super) const WINDOW_LABEL: &str = "oopz-captcha";
const CLOSE_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CaptchaTicket {
    pub(crate) ticket: String,
    pub(crate) rand_str: String,
}

#[derive(Default)]
struct Inner {
    generation: u64,
    pending: Option<(u64, oneshot::Sender<AppResult<CaptchaTicket>>)>,
}

#[derive(Default)]
pub struct OopzCaptchaState {
    pub(super) lifecycle: tokio::sync::Mutex<()>,
    inner: Mutex<Inner>,
    closed: Notify,
}

impl OopzCaptchaState {
    pub(super) fn start(&self, tx: oneshot::Sender<AppResult<CaptchaTicket>>) -> AppResult<u64> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| AppError::Other("人机验证状态锁损坏".into()))?;
        inner.generation = inner.generation.wrapping_add(1);
        let generation = inner.generation;
        if let Some((_, old)) = inner.pending.take() {
            let _ = old.send(Err(AppError::Cancelled));
        }
        inner.pending = Some((generation, tx));
        Ok(generation)
    }

    pub(super) fn resolve(&self, generation: u64, result: AppResult<CaptchaTicket>) {
        if let Ok(mut inner) = self.inner.lock()
            && inner
                .pending
                .as_ref()
                .is_some_and(|(g, _)| *g == generation)
            && let Some((_, tx)) = inner.pending.take()
        {
            let _ = tx.send(result);
        }
    }

    pub(super) fn is_current(&self, generation: u64) -> bool {
        self.inner
            .lock()
            .is_ok_and(|inner| inner.generation == generation)
    }

    pub(super) fn notify_closed(&self) {
        self.closed.notify_waiters();
    }
}

pub(super) fn schedule_destroy(app: &AppHandle, generation: u64) {
    let close_app = app.clone();
    let _ = app.run_on_main_thread(move || {
        if close_app.state::<OopzCaptchaState>().is_current(generation)
            && let Some(w) = close_app.get_webview_window(WINDOW_LABEL)
        {
            let _ = w.destroy();
        }
    });
}

pub(super) struct Guard {
    pub(super) app: AppHandle,
    pub(super) generation: u64,
    pub(super) armed: bool,
}

impl Drop for Guard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let state = self.app.state::<OopzCaptchaState>();
        state.resolve(self.generation, Err(AppError::Cancelled));
        if state.is_current(self.generation) {
            schedule_destroy(&self.app, self.generation);
        }
    }
}

pub(super) async fn wait_window_closed<F, G>(
    closed: &Notify,
    wait: Duration,
    is_open: F,
    destroy: G,
) -> AppResult<()>
where
    F: Fn() -> bool,
    G: FnOnce() -> AppResult<()>,
{
    let notified = closed.notified();
    tokio::pin!(notified);
    notified.as_mut().enable();
    destroy()?;
    if is_open() && tokio::time::timeout(wait, notified).await.is_err() && is_open() {
        return Err(AppError::Other("关闭旧人机验证窗口超时".into()));
    }
    Ok(())
}

pub(super) async fn ensure_closed(app: &AppHandle, state: &OopzCaptchaState) -> AppResult<()> {
    let Some(existing) = app.get_webview_window(WINDOW_LABEL) else {
        return Ok(());
    };
    wait_window_closed(
        &state.closed,
        CLOSE_WAIT,
        || app.get_webview_window(WINDOW_LABEL).is_some(),
        || {
            existing
                .destroy()
                .map_err(|e| AppError::Other(e.to_string()))
        },
    )
    .await
}
