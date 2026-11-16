use std::sync::Mutex;

use tokio::sync::watch;

type Result<T> = std::result::Result<T, String>;
type Task<T> = watch::Receiver<Option<Result<T>>>;

pub(super) struct Loader<T> {
    task: Mutex<Option<Task<T>>>,
}

impl<T: Clone + Send + Sync + 'static> Loader<T> {
    pub const fn new() -> Self {
        Self {
            task: Mutex::new(None),
        }
    }

    pub fn value(&self) -> Option<T> {
        self.task
            .lock()
            .ok()?
            .as_ref()?
            .borrow()
            .as_ref()?
            .as_ref()
            .ok()
            .cloned()
    }

    pub async fn get(&self, init: impl Future<Output = Result<T>> + Send + 'static) -> Result<T> {
        let mut rx = {
            let mut task = self.task.lock().map_err(|_| "组件状态锁失效".to_owned())?;
            if task.as_ref().is_none_or(|rx| {
                matches!(&*rx.borrow(), Some(Err(_)))
                    || (rx.has_changed().is_err() && rx.borrow().is_none())
            }) {
                let (tx, rx) = watch::channel(None);
                *task = Some(rx);
                tauri::async_runtime::spawn(async move {
                    let _ = tx.send(Some(init.await));
                });
            }
            task.as_ref()
                .ok_or_else(|| "组件任务未启动".to_owned())?
                .clone()
        };
        loop {
            if let Some(value) = rx.borrow_and_update().clone() {
                return value;
            }
            rx.changed()
                .await
                .map_err(|_| "组件任务已结束".to_owned())?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[tokio::test]
    async fn retries_failures_and_caches_success() {
        let loader = Loader::new();
        assert!(
            loader
                .get(async { Err::<u8, _>("offline".into()) })
                .await
                .is_err()
        );
        assert_eq!(loader.value(), None);
        assert_eq!(loader.get(async { Ok(7) }).await.unwrap(), 7);
        assert_eq!(
            loader.get(async { panic!("already ready") }).await.unwrap(),
            7
        );
    }

    #[tokio::test]
    async fn concurrent_callers_share_initialization_after_a_waiter_cancels() {
        let loader = Loader::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let (started, ready) = tokio::sync::oneshot::channel();
        let (finish, done) = tokio::sync::oneshot::channel();
        let count = calls.clone();
        let mut first = Box::pin(loader.get(async move {
            count.fetch_add(1, Ordering::SeqCst);
            let _ = started.send(());
            let _ = done.await;
            Ok(9)
        }));
        tokio::select! {
            _ = ready => {},
            _ = &mut first => panic!("must wait"),
        }
        drop(first);
        let second = loader.get(async { panic!("duplicate initialization") });
        tokio::pin!(second);
        tokio::select! {
            biased;
            _ = &mut second => panic!("must wait"),
            () = tokio::task::yield_now() => {},
        }
        finish.send(()).unwrap();
        assert_eq!(second.await.unwrap(), 9);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
