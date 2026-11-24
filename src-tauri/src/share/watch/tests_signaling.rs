use std::sync::Arc;

use tokio::sync::oneshot;

use super::super::bridge::Vendor;
use super::super::signaling::ShareSignaling;
use super::pacing::fetch_watch_token;
use super::{Request, Session, WatchState};
use crate::error::{AppError, AppResult};

#[derive(Default)]
struct MockWatchSignaling {
    calls: std::sync::Mutex<Vec<String>>,
    start_error: Option<String>,
}

#[async_trait::async_trait]
impl ShareSignaling for MockWatchSignaling {
    async fn start_live(
        &self,
        _channel_id: &str,
        _user_id: &str,
        _tier: super::super::signaling::Tier,
        _vendor: Vendor,
    ) -> AppResult<super::super::signaling::LiveGrant> {
        Err(AppError::Other("unused".into()))
    }

    async fn update_live(
        &self,
        _channel_id: &str,
        _user_id: &str,
        _tier: super::super::signaling::Tier,
    ) -> AppResult<u64> {
        Err(AppError::Other("unused".into()))
    }

    async fn refresh_live(
        &self,
        _channel_id: &str,
        _vendor: Vendor,
    ) -> AppResult<super::super::signaling::RoomCredentials> {
        Err(AppError::Other("unused".into()))
    }

    async fn start_watch(
        &self,
        channel_id: &str,
        liver: &str,
    ) -> AppResult<super::super::signaling::WatchGrant> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("watch:{channel_id}:{liver}"));
        if let Some(msg) = &self.start_error {
            return Err(AppError::Other(msg.clone()));
        }
        Ok(super::super::signaling::WatchGrant {
            vendor: Vendor::Agora,
            credentials: super::super::signaling::RoomCredentials {
                app_id: "app".into(),
                channel_name: "room".into(),
                token: "watch-tok".into(),
            },
            rtc_user_id: None,
            rtc_liver: None,
        })
    }

    async fn refresh_watch(
        &self,
        channel_id: &str,
        liver: &str,
    ) -> AppResult<super::super::signaling::RoomCredentials> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("refresh_watch:{channel_id}:{liver}"));
        Ok(super::super::signaling::RoomCredentials {
            app_id: "app".into(),
            channel_name: "room".into(),
            token: "watch-renewed".into(),
        })
    }
}

#[tokio::test]
async fn watch_session_uses_signaling_and_refreshes_token() {
    let sig = Arc::new(MockWatchSignaling {
        calls: std::sync::Mutex::new(Vec::new()),
        start_error: Some("房间未开播".into()),
    });
    let req = Request {
        channel_id: "ch-2".into(),
        user_id: "u-1".into(),
        liver: "u-9".into(),
        volume: 80,
    };
    assert_eq!(
        fetch_watch_token(sig.as_ref(), &req).await.unwrap(),
        "watch-renewed"
    );
    let (done_tx, done_rx) = oneshot::channel();
    let done_tx = std::sync::Mutex::new(Some(done_tx));
    let (_, rebuilt) = tokio::sync::watch::channel((0u64, false));
    let session = Session::start(
        sig.clone(),
        req,
        1,
        Arc::new(move |s| {
            if let WatchState::Ended { message } = s
                && let Some(tx) = done_tx.lock().unwrap().take()
            {
                let _ = tx.send(message);
            }
        }),
        Box::new(|_| Ok(())),
        Box::pin(std::future::pending()),
        rebuilt,
    );
    let ended = done_rx.await.unwrap();
    session.stop().await;
    assert_eq!(
        *sig.calls.lock().unwrap(),
        vec![
            "refresh_watch:ch-2:u-9".to_owned(),
            "watch:ch-2:u-9".to_owned(),
        ]
    );
    assert_eq!(ended.as_deref(), Some("房间未开播"));
}

#[tokio::test]
async fn own_watch_skips_remote_signaling_when_not_sharing() {
    let _guard = super::super::push::LIVE_VENDOR_TEST_LOCK.lock().await;
    let sig = Arc::new(MockWatchSignaling::default());
    let (done_tx, done_rx) = oneshot::channel();
    let done_tx = std::sync::Mutex::new(Some(done_tx));
    let (_, rebuilt) = tokio::sync::watch::channel((0u64, false));
    let session = Session::start(
        sig.clone(),
        Request {
            channel_id: "ch-2".into(),
            user_id: "u-1".into(),
            liver: "u-1".into(),
            volume: 100,
        },
        1,
        Arc::new(move |s| {
            if let WatchState::Ended { message } = s
                && let Some(tx) = done_tx.lock().unwrap().take()
            {
                let _ = tx.send(message);
            }
        }),
        Box::new(|_| Ok(())),
        Box::pin(std::future::pending()),
        rebuilt,
    );
    let ended = done_rx.await.unwrap();
    session.stop().await;
    assert!(sig.calls.lock().unwrap().is_empty());
    assert_eq!(ended.as_deref(), Some("没有在屏幕共享"));
}
