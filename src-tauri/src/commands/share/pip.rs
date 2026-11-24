use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::error::{AppError, AppResult};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct PipId {
    generation: u64,
    seq: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PipSlot {
    #[default]
    None,
    Open(PipId),
    Closing,
}

#[derive(Default)]
pub struct PipState {
    slot: Mutex<PipSlot>,
    closed: tokio::sync::Notify,
}

impl PipState {
    fn slot(&self) -> std::sync::MutexGuard<'_, PipSlot> {
        self.slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn current(&self) -> Option<PipId> {
        match *self.slot() {
            PipSlot::Open(id) => Some(id),
            _ => None,
        }
    }

    fn begin_close(&self, destroy: impl FnOnce() -> AppResult<bool>) -> AppResult<()> {
        let prev = {
            let mut slot = self.slot();
            let PipSlot::Open(prev) = *slot else {
                return Ok(());
            };
            *slot = PipSlot::Closing;
            prev
        };
        let reset = match destroy() {
            Ok(alive) => !alive,
            Err(e) => {
                {
                    let mut slot = self.slot();
                    if *slot == PipSlot::Closing {
                        *slot = PipSlot::Open(prev);
                    }
                }
                self.closed.notify_waiters();
                return Err(e);
            }
        };
        if reset {
            *self.slot() = PipSlot::None;
            self.closed.notify_waiters();
        }
        Ok(())
    }

    fn reset_if_gone(&self, exists: impl Fn() -> bool) -> bool {
        if exists() {
            return false;
        }
        let mut slot = self.slot();
        if *slot == PipSlot::Closing {
            *slot = PipSlot::None;
        }
        true
    }

    async fn claim(
        &self,
        id: PipId,
        wait: std::time::Duration,
        exists: impl Fn() -> bool,
        destroy: impl Fn() -> AppResult<bool>,
    ) -> AppResult<()> {
        let mut retried = false;
        loop {
            let notified = {
                let mut slot = self.slot();
                match *slot {
                    PipSlot::None => {
                        *slot = PipSlot::Open(id);
                        return Ok(());
                    }
                    PipSlot::Open(_) => None,
                    PipSlot::Closing => Some(self.closed.notified()),
                }
            };
            let Some(n) = notified else {
                self.begin_close(&destroy)?;
                continue;
            };
            if self.reset_if_gone(&exists) {
                continue;
            }
            if tokio::time::timeout(wait, n).await.is_err() {
                if retried || !self.reset_if_gone(&exists) {
                    return Err(AppError::Other("悬浮窗未能关闭".into()));
                }
                retried = true;
            }
        }
    }

    fn destroyed(&self, id: PipId) {
        {
            let mut slot = self.slot();
            if matches!(*slot, PipSlot::Closing) || *slot == PipSlot::Open(id) {
                *slot = PipSlot::None;
            }
        }
        self.closed.notify_waiters();
    }

    fn failed(&self, id: PipId) {
        let mut slot = self.slot();
        if *slot == PipSlot::Open(id) {
            *slot = PipSlot::None;
        }
    }
}

fn destroy_pip(app: &AppHandle) -> AppResult<bool> {
    let Some(w) = app.get_webview_window(PIP_LABEL) else {
        return Ok(false);
    };
    w.destroy().map_err(|e| AppError::Other(e.to_string()))?;
    Ok(true)
}

pub(super) async fn open(
    generation: u64,
    seq: u64,
    app: AppHandle,
    pips: &PipState,
) -> AppResult<()> {
    let id = PipId { generation, seq };
    pips.claim(
        id,
        PIP_CLOSE_WAIT,
        || app.get_webview_window(PIP_LABEL).is_some(),
        || destroy_pip(&app),
    )
    .await?;
    let pip = build_pip(&app).inspect_err(|_| pips.failed(id))?;
    crate::pipsize::set_ratio(16, 9);
    let target = pip.clone();
    if let Err(e) = app.run_on_main_thread(move || crate::pipsize::init(&target)) {
        log::warn!("无法安装悬浮窗子类: {e}");
    }
    let handle = app.clone();
    pip.on_window_event(move |e| {
        if matches!(e, tauri::WindowEvent::Destroyed) {
            use tauri::Emitter;
            handle.state::<PipState>().destroyed(id);
            let _ = handle.emit_to("main", PIP_CLOSED_EVENT, id);
        }
    });
    Ok(())
}

fn build_pip(app: &AppHandle) -> AppResult<tauri::WebviewWindow> {
    use tauri::{WebviewUrl, WebviewWindowBuilder};
    let (x, y) = app
        .get_webview_window("main")
        .and_then(|m| m.current_monitor().ok().flatten())
        .map_or((100.0, 100.0), |mon| {
            let s = mon.scale_factor();
            let (p, z) = (mon.position(), mon.size());
            (
                f64::from(p.x) / s + f64::from(z.width) / s - PIP_W - 24.0,
                f64::from(p.y) / s + f64::from(z.height) / s - PIP_H - 72.0,
            )
        });
    WebviewWindowBuilder::new(app, PIP_LABEL, WebviewUrl::App("index.html?pip".into()))
        .title("屏幕共享")
        .inner_size(PIP_W, PIP_H)
        .min_inner_size(crate::pipsize::MIN_W, crate::pipsize::MIN_H)
        .position(x, y)
        .visible(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(true)
        .focused(false)
        .build()
        .map_err(|e| AppError::Other(e.to_string()))
}

pub(super) fn ratio(width: u32, height: u32, app: &AppHandle, pips: &PipState) -> AppResult<()> {
    if width == 0 || height == 0 || pips.current().is_none() {
        return Ok(());
    }
    let Some(w) = app.get_webview_window(PIP_LABEL) else {
        return Ok(());
    };
    crate::pipsize::set_ratio(width, height);
    let size = w.inner_size().map_err(|e| AppError::Other(e.to_string()))?;
    let scale = w.scale_factor().unwrap_or(1.0);
    #[allow(clippy::cast_possible_truncation)]
    let min = |v: f64| (v * scale).round() as i64;
    let ratio = (i64::from(width), i64::from(height));
    let mut cw = i64::from(size.width).max(min(crate::pipsize::MIN_W));
    let mut ch = crate::pipsize::height_for(cw, ratio);
    if ch < min(crate::pipsize::MIN_H) {
        ch = min(crate::pipsize::MIN_H);
        cw = crate::pipsize::width_for(ch, ratio);
    }
    let cw = u32::try_from(cw).unwrap_or(size.width).max(1);
    let ch = u32::try_from(ch).unwrap_or(size.height).max(1);
    if (cw, ch) != (size.width, size.height) {
        w.set_size(tauri::PhysicalSize::new(cw, ch))
            .map_err(|e| AppError::Other(e.to_string()))?;
    }
    Ok(())
}

pub(super) fn close(app: &AppHandle, pips: &PipState) -> AppResult<()> {
    pips.begin_close(|| destroy_pip(app))
}

const PIP_LABEL: &str = "pip";
const PIP_CLOSED_EVENT: &str = "watch://pip-closed";
const PIP_CLOSE_WAIT: std::time::Duration = std::time::Duration::from_secs(3);
const PIP_W: f64 = 480.0;
const PIP_H: f64 = 270.0;

#[cfg(test)]
mod pip_tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;

    const A: PipId = PipId {
        generation: 7,
        seq: 1,
    };
    const B: PipId = PipId {
        generation: 7,
        seq: 2,
    };
    const WAIT: Duration = Duration::from_secs(3);

    fn slot(p: &PipState) -> PipSlot {
        *p.slot()
    }

    #[tokio::test]
    async fn opens_from_none() {
        let p = PipState::default();
        p.claim(A, WAIT, || false, || panic!("不应关闭"))
            .await
            .unwrap();
        assert_eq!(slot(&p), PipSlot::Open(A));
        assert_eq!(p.current(), Some(A));
    }

    #[test]
    fn close_waits_for_destroyed() {
        let p = PipState::default();
        *p.slot() = PipSlot::Open(A);
        p.begin_close(|| Ok(true)).unwrap();
        assert_eq!(slot(&p), PipSlot::Closing);
        assert_eq!(p.current(), None);
        p.begin_close(|| panic!("不应重复关闭")).unwrap();
        p.destroyed(A);
        assert_eq!(slot(&p), PipSlot::None);
    }

    #[test]
    fn close_without_window_resets() {
        let p = PipState::default();
        *p.slot() = PipSlot::Open(A);
        p.begin_close(|| Ok(false)).unwrap();
        assert_eq!(slot(&p), PipSlot::None);
    }

    #[tokio::test(start_paused = true)]
    async fn reopen_waits_until_destroyed() {
        let p = std::sync::Arc::new(PipState::default());
        *p.slot() = PipSlot::Open(A);
        let destroys = std::sync::Arc::new(AtomicUsize::new(0));
        let task = {
            let (p, d) = (p.clone(), destroys.clone());
            tokio::spawn(async move {
                p.claim(
                    B,
                    WAIT,
                    || true,
                    || {
                        d.fetch_add(1, Ordering::SeqCst);
                        Ok(true)
                    },
                )
                .await
            })
        };
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(destroys.load(Ordering::SeqCst), 1);
        assert_eq!(slot(&p), PipSlot::Closing);
        p.destroyed(A);
        task.await.unwrap().unwrap();
        assert_eq!(slot(&p), PipSlot::Open(B));
    }

    #[tokio::test(start_paused = true)]
    async fn reopen_times_out() {
        let p = PipState::default();
        *p.slot() = PipSlot::Closing;
        assert!(p.claim(B, WAIT, || true, || Ok(true)).await.is_err());
        assert_eq!(slot(&p), PipSlot::Closing);
    }

    #[tokio::test(start_paused = true)]
    async fn closing_without_window_opens_immediately() {
        let p = PipState::default();
        *p.slot() = PipSlot::Closing;
        let start = tokio::time::Instant::now();
        p.claim(B, WAIT, || false, || panic!("不应关闭"))
            .await
            .unwrap();
        assert_eq!(start.elapsed(), Duration::ZERO);
        assert_eq!(slot(&p), PipSlot::Open(B));
    }

    #[tokio::test(start_paused = true)]
    async fn timeout_retries_once_window_gone() {
        let p = PipState::default();
        *p.slot() = PipSlot::Closing;
        let checks = AtomicUsize::new(0);
        p.claim(
            B,
            WAIT,
            || checks.fetch_add(1, Ordering::SeqCst) == 0,
            || panic!("不应关闭"),
        )
        .await
        .unwrap();
        assert_eq!(slot(&p), PipSlot::Open(B));
        p.destroyed(A);
        assert_eq!(slot(&p), PipSlot::Open(B));
    }

    #[test]
    fn destroy_error_restores_open() {
        let p = PipState::default();
        *p.slot() = PipSlot::Open(A);
        assert!(p.begin_close(|| Err(AppError::Other("x".into()))).is_err());
        assert_eq!(slot(&p), PipSlot::Open(A));
    }

    #[tokio::test(start_paused = true)]
    async fn claim_reports_destroy_error() {
        let p = PipState::default();
        *p.slot() = PipSlot::Open(A);
        let r = p
            .claim(B, WAIT, || true, || Err(AppError::Other("x".into())))
            .await;
        assert!(r.is_err());
        assert_eq!(slot(&p), PipSlot::Open(A));
    }

    #[test]
    fn stale_destroyed_keeps_newer_window() {
        let p = PipState::default();
        *p.slot() = PipSlot::Open(B);
        p.destroyed(A);
        assert_eq!(slot(&p), PipSlot::Open(B));
        p.failed(A);
        assert_eq!(slot(&p), PipSlot::Open(B));
        p.failed(B);
        assert_eq!(slot(&p), PipSlot::None);
    }

    #[test]
    fn pip_closed_carries_seq() {
        let v = serde_json::to_value(A).unwrap();
        assert_eq!(v, serde_json::json!({ "generation": 7, "seq": 1 }));
    }
}
