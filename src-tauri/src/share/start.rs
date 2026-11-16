use std::sync::{Arc, Mutex, OnceLock};

use tokio::sync::{mpsc, oneshot};

use crate::error::{AppError, AppResult};

type Job = Box<dyn FnOnce() + Send>;

static NATIVE: OnceLock<mpsc::UnboundedSender<Job>> = OnceLock::new();

struct Pending<T> {
    result: Arc<Mutex<Option<AppResult<T>>>>,
    consumed: std::sync::mpsc::Sender<()>,
}

impl<T> Pending<T> {
    fn take(self) -> AppResult<T> {
        let result = self
            .result
            .lock()
            .map_err(|_| AppError::Cancelled)?
            .take()
            .ok_or(AppError::Cancelled)?;
        let _ = self.consumed.send(());
        result
    }
}

fn dispatch(job: Job) -> AppResult<()> {
    let queue = NATIVE.get_or_init(|| {
        let (tx, mut rx) = mpsc::unbounded_channel::<Job>();
        tauri::async_runtime::spawn(async move {
            while let Some(job) = rx.recv().await {
                if let Err(error) = tauri::async_runtime::spawn_blocking(job).await {
                    log::warn!("原生共享任务失败：{error}");
                }
            }
        });
        tx
    });
    queue.send(job).map_err(|_| AppError::Cancelled)
}

pub(super) fn retire(value: impl Send + 'static) {
    if let Err(error) = dispatch(Box::new(move || drop(value))) {
        log::warn!("原生共享清理失败：{error}");
    }
}

pub(super) async fn native<T: Send + 'static>(
    init: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    let (tx, rx) = oneshot::channel();
    dispatch(Box::new(move || {
        if tx.is_closed() {
            return;
        }
        let result = Arc::new(Mutex::new(Some(init())));
        let (consumed, done) = std::sync::mpsc::channel();
        let _ = tx.send(Pending {
            result: result.clone(),
            consumed,
        });
        let _ = done.recv();
        if let Ok(mut held) = result.lock() {
            drop(held.take());
        }
    }))?;
    rx.await.map_err(|_| AppError::Cancelled)?.take()
}

pub(super) async fn until_stopped<T>(
    stop: &mut oneshot::Receiver<()>,
    operation: impl Future<Output = AppResult<T>>,
) -> AppResult<T> {
    tokio::select! {
        biased;
        _ = stop => Err(AppError::Cancelled),
        result = operation => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use std::time::Duration;

    struct Resource(Arc<AtomicBool>);

    impl Drop for Resource {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn stop_interrupts_pending_startup() {
        let (tx, mut rx) = oneshot::channel();
        tx.send(()).unwrap();
        let result = tokio::time::timeout(
            Duration::from_millis(100),
            until_stopped(&mut rx, std::future::pending::<AppResult<()>>()),
        )
        .await;
        assert!(matches!(result, Ok(Err(AppError::Cancelled))));
    }

    #[tokio::test]
    async fn cancelled_native_start_is_reaped_before_the_next_start() {
        let dropped = Arc::new(AtomicBool::new(false));
        let old = dropped.clone();
        let (entered, running) = oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let task = tauri::async_runtime::spawn(native(move || {
            let _ = entered.send(());
            wait.recv().unwrap();
            Ok(Resource(old))
        }));
        running.await.unwrap();
        task.abort();
        let _ = task.await;
        let next = tauri::async_runtime::spawn(native(move || {
            assert!(dropped.load(Ordering::SeqCst));
            Ok(())
        }));
        release.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(2), next)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }
    #[tokio::test]
    async fn waiting_native_start_can_be_cancelled_without_running() {
        let (entered, running) = oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let first = tauri::async_runtime::spawn(native(move || {
            let _ = entered.send(());
            wait.recv().unwrap();
            Ok(())
        }));
        running.await.unwrap();
        let ran = Arc::new(AtomicBool::new(false));
        let called = ran.clone();
        let task = tauri::async_runtime::spawn(native(move || {
            called.store(true, Ordering::SeqCst);
            Ok(())
        }));
        tokio::task::yield_now().await;
        task.abort();
        let _ = task.await;
        release.send(()).unwrap();
        first.await.unwrap().unwrap();
        native(|| Ok(())).await.unwrap();
        assert!(!ran.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn stop_cancels_a_stalled_http_response() {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (stop, mut stopped) = oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = [0; 4096];
            assert!(socket.read(&mut bytes).await.unwrap() > 0);
            stop.send(()).unwrap();
            tokio::time::timeout(Duration::from_secs(2), socket.read(&mut bytes))
                .await
                .unwrap()
                .unwrap()
        });
        let result = until_stopped(&mut stopped, async {
            reqwest::Client::builder()
                .no_proxy()
                .build()?
                .get(format!("http://{addr}/sdk"))
                .send()
                .await?
                .bytes()
                .await?;
            Ok(())
        })
        .await;
        assert!(matches!(result, Err(AppError::Cancelled)));
        assert_eq!(server.await.unwrap(), 0);
    }
    #[tokio::test]
    async fn cancelled_native_update_is_reaped_before_new_start() {
        let dropped = Arc::new(AtomicBool::new(false));
        let resource = Resource(dropped.clone());
        let (entered, running) = oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let task = tauri::async_runtime::spawn(native(move || {
            let _ = entered.send(());
            wait.recv().unwrap();
            Ok(((), resource))
        }));
        running.await.unwrap();
        task.abort();
        let _ = task.await;
        let next = tauri::async_runtime::spawn(native(move || {
            assert!(dropped.load(Ordering::SeqCst));
            Ok(())
        }));
        release.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(2), next)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }
}
