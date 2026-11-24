use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};

use super::super::bridge::{SourceKind, Vendor};
use super::super::signaling::{ShareSignaling, Tier};
use super::driver::{Push, STOP_REMOTE_TIMEOUT, fetch_renew_token, fetch_update_kbps, stop_remote};
use super::{Control, Request, Session, ShareEvent};
use crate::error::{AppError, AppResult};

async fn stopped_control_request(renewal: bool) {
    use tokio::io::AsyncReadExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (accepted, received) = oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buffer = [0; 2048];
        assert!(socket.read(&mut buffer).await.unwrap() > 0);
        accepted.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(2), socket.read(&mut buffer))
            .await
            .unwrap()
            .unwrap()
    });
    let (stop, mut stopped) = oneshot::channel();
    let (control, mut controls) = mpsc::unbounded_channel();
    let done = tauri::async_runtime::spawn(async move {
        let operation = async {
            let reply = match controls.recv().await.unwrap() {
                Control::Update(_, reply) if !renewal => reply,
                Control::Renew(reply) if renewal => reply,
                _ => panic!("unexpected control"),
            };
            let response = reqwest::Client::builder()
                .no_proxy()
                .build()?
                .post(format!("http://{addr}/control"))
                .send()
                .await?
                .bytes()
                .await;
            let _ = reply.send(response.map(|_| ()).map_err(AppError::from));
            Ok(())
        };
        assert!(matches!(
            super::super::start::until_stopped(&mut stopped, operation).await,
            Err(AppError::Cancelled)
        ));
    });
    let session = Session {
        stop: Some(stop),
        control,
        done,
        channel_id: "c".into(),
        generation: 1,
    };
    let held = Arc::new(tokio::sync::Mutex::new(Some(session)));
    let reply = {
        let guard = held.lock().await;
        let session = guard.as_ref().unwrap();
        if renewal {
            let (tx, rx) = oneshot::channel();
            session.control.send(Control::Renew(tx)).unwrap();
            rx
        } else {
            session
                .update_request(Tier {
                    resolution: 720,
                    frame_rate: 30,
                    mode: 0,
                })
                .unwrap()
        }
    };
    received.await.unwrap();
    let stopped = async {
        let old = held.lock().await.take().unwrap();
        old.stop().await;
    };
    tokio::time::timeout(Duration::from_secs(1), stopped)
        .await
        .unwrap();
    assert!(reply.await.is_err());
    assert_eq!(server.await.unwrap(), 0);
}

#[tokio::test]
async fn stop_interrupts_stalled_update_without_holding_session_lock() {
    stopped_control_request(false).await;
}

#[tokio::test]
async fn stop_interrupts_stalled_renewal() {
    stopped_control_request(true).await;
}

#[derive(Default)]
struct MockSignaling {
    calls: std::sync::Mutex<Vec<String>>,
    start_error: Option<String>,
    stop_entered: std::sync::Mutex<Option<oneshot::Sender<()>>>,
    hang_stop: bool,
}

#[async_trait::async_trait]
impl ShareSignaling for MockSignaling {
    async fn start_live(
        &self,
        channel_id: &str,
        user_id: &str,
        tier: Tier,
        vendor: Vendor,
    ) -> AppResult<super::super::signaling::LiveGrant> {
        self.calls.lock().unwrap().push(format!(
            "start:{channel_id}:{user_id}:{}p{}:{vendor:?}",
            tier.resolution, tier.frame_rate
        ));
        if let Some(msg) = &self.start_error {
            return Err(AppError::Other(msg.clone()));
        }
        Ok(super::super::signaling::LiveGrant {
            vendor,
            max_bitrate: 3_200_000,
            credentials: super::super::signaling::RoomCredentials {
                app_id: "app".into(),
                channel_name: "room".into(),
                token: "tok".into(),
            },
            rtc_user_id: None,
        })
    }

    async fn update_live(&self, channel_id: &str, user_id: &str, tier: Tier) -> AppResult<u64> {
        self.calls.lock().unwrap().push(format!(
            "update:{channel_id}:{user_id}:{}p{}",
            tier.resolution, tier.frame_rate
        ));
        Ok(4_500_000)
    }

    async fn refresh_live(
        &self,
        channel_id: &str,
        vendor: Vendor,
    ) -> AppResult<super::super::signaling::RoomCredentials> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("refresh:{channel_id}:{vendor:?}"));
        Ok(super::super::signaling::RoomCredentials {
            app_id: "app".into(),
            channel_name: "room".into(),
            token: "renewed-token".into(),
        })
    }

    async fn stop_live(&self, channel_id: &str, user_id: &str) -> AppResult<()> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("stop:{channel_id}:{user_id}"));
        if let Some(tx) = self.stop_entered.lock().unwrap().take() {
            let _ = tx.send(());
        }
        if self.hang_stop {
            std::future::pending::<()>().await;
        }
        Ok(())
    }

    async fn start_watch(
        &self,
        _channel_id: &str,
        _liver: &str,
    ) -> AppResult<super::super::signaling::WatchGrant> {
        Err(AppError::Other("unused".into()))
    }

    async fn refresh_watch(
        &self,
        _channel_id: &str,
        _liver: &str,
    ) -> AppResult<super::super::signaling::RoomCredentials> {
        Err(AppError::Other("unused".into()))
    }
}

fn sample_request() -> Request {
    Request {
        channel_id: "ch-9".into(),
        user_id: "u-7".into(),
        source_kind: SourceKind::Screen,
        source_id: 1,
        source_pid: 0,
        tier: Tier {
            resolution: 1080,
            frame_rate: 30,
            mode: 0,
        },
        audio: false,
        vendor: Vendor::Agora,
    }
}

#[tokio::test]
async fn mock_signaling_drives_push_update_refresh_and_stop() {
    let sig = Arc::new(MockSignaling::default());
    let req = sample_request();
    let tier = Tier {
        resolution: 720,
        frame_rate: 60,
        mode: 0,
    };
    assert_eq!(
        fetch_update_kbps(sig.as_ref(), &req, tier).await.unwrap(),
        4500
    );
    assert_eq!(
        fetch_renew_token(sig.as_ref(), &req, Vendor::Agora)
            .await
            .unwrap(),
        "renewed-token"
    );

    let mut unstarted = Push::default();
    stop_remote(sig.as_ref(), &req, &mut unstarted).await;
    let mut started = Push {
        started: true,
        ..Push::default()
    };
    stop_remote(sig.as_ref(), &req, &mut started).await;
    assert!(!started.started);
    stop_remote(sig.as_ref(), &req, &mut started).await;

    assert_eq!(
        *sig.calls.lock().unwrap(),
        vec![
            "update:ch-9:u-7:720p60".to_owned(),
            "refresh:ch-9:Agora".to_owned(),
            "stop:ch-9:u-7".to_owned(),
        ]
    );
}

#[tokio::test]
async fn push_session_uses_signaling_and_skips_stop_live_on_start_error() {
    let sig = Arc::new(MockSignaling {
        start_error: Some("档位不可用".into()),
        ..MockSignaling::default()
    });
    let (done_tx, done_rx) = oneshot::channel();
    let done_tx = std::sync::Mutex::new(Some(done_tx));
    let (_, rebuilt) = tokio::sync::watch::channel((0u64, false));
    let session = Session::start(
        sig.clone(),
        sample_request(),
        1,
        Arc::new(move |e| {
            if let ShareEvent::Ended { message } = e
                && let Some(tx) = done_tx.lock().unwrap().take()
            {
                let _ = tx.send(message);
            }
        }),
        Box::pin(std::future::pending()),
        rebuilt,
    );
    let ended = done_rx.await.unwrap();
    session.stop().await;
    assert_eq!(
        *sig.calls.lock().unwrap(),
        vec!["start:ch-9:u-7:1080p30:Agora".to_owned()]
    );
    assert_eq!(ended.as_deref(), Some("档位不可用"));
}

#[tokio::test]
async fn push_session_calls_stop_live_once_when_native_start_fails_after_start_live() {
    let sig = Arc::new(MockSignaling::default());
    let mut req = sample_request();
    req.vendor = Vendor::Volc;
    let (done_tx, done_rx) = oneshot::channel();
    let done_tx = std::sync::Mutex::new(Some(done_tx));
    let (_, rebuilt) = tokio::sync::watch::channel((0u64, false));
    let session = Session::start(
        sig.clone(),
        req,
        1,
        Arc::new(move |e| {
            if let ShareEvent::Ended { message } = e
                && let Some(tx) = done_tx.lock().unwrap().take()
            {
                let _ = tx.send(message);
            }
        }),
        Box::pin(std::future::pending()),
        rebuilt,
    );
    let ended = tokio::time::timeout(Duration::from_secs(2), done_rx)
        .await
        .unwrap()
        .unwrap();
    session.stop().await;
    assert_eq!(
        *sig.calls.lock().unwrap(),
        vec![
            "start:ch-9:u-7:1080p30:Volc".to_owned(),
            "stop:ch-9:u-7".to_owned(),
        ]
    );
    assert_eq!(ended.as_deref(), Some("屏幕共享线程未启动"));
}

#[tokio::test(start_paused = true)]
async fn stop_remote_times_out_when_stop_live_hangs() {
    let sig = Arc::new(MockSignaling {
        hang_stop: true,
        ..MockSignaling::default()
    });
    let req = sample_request();
    let mut push = Push {
        started: true,
        ..Push::default()
    };
    let t = tokio::time::Instant::now();
    stop_remote(sig.as_ref(), &req, &mut push).await;
    assert!(!push.started);
    assert!(t.elapsed() >= STOP_REMOTE_TIMEOUT);
    assert_eq!(*sig.calls.lock().unwrap(), vec!["stop:ch-9:u-7".to_owned()]);
}

#[tokio::test]
async fn stop_interrupts_stalled_stop_live_on_error_exit() {
    let (entered_tx, entered_rx) = oneshot::channel();
    let sig = Arc::new(MockSignaling {
        stop_entered: std::sync::Mutex::new(Some(entered_tx)),
        hang_stop: true,
        ..MockSignaling::default()
    });
    let mut req = sample_request();
    req.vendor = Vendor::Volc;
    let (done_tx, done_rx) = oneshot::channel();
    let done_tx = std::sync::Mutex::new(Some(done_tx));
    let (_, rebuilt) = tokio::sync::watch::channel((0u64, false));
    let session = Session::start(
        sig.clone(),
        req,
        1,
        Arc::new(move |e| {
            if let ShareEvent::Ended { message } = e
                && let Some(tx) = done_tx.lock().unwrap().take()
            {
                let _ = tx.send(message);
            }
        }),
        Box::pin(std::future::pending()),
        rebuilt,
    );
    tokio::time::timeout(Duration::from_secs(2), entered_rx)
        .await
        .unwrap()
        .unwrap();
    let t = std::time::Instant::now();
    tokio::time::timeout(Duration::from_secs(1), session.stop())
        .await
        .unwrap();
    assert!(t.elapsed() < STOP_REMOTE_TIMEOUT);
    assert_eq!(done_rx.await.unwrap(), None);
    assert_eq!(
        *sig.calls.lock().unwrap(),
        vec![
            "start:ch-9:u-7:1080p30:Volc".to_owned(),
            "stop:ch-9:u-7".to_owned(),
        ]
    );
}
