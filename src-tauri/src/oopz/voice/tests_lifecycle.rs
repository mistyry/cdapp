use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::{mpsc, oneshot};

use super::ctl::{JoinWait, await_with_offline_ctl, exit_room_timeout, wait_for_join};
use super::lane::{VoiceNativeLane, teardown_resources};
use super::tests::test_sink;
use crate::audio::mic::MicStatus;
use crate::voice::{Ctl, MicPrefs, VoiceEvent, prefs_get};

#[tokio::test]
async fn await_with_offline_ctl_processes_controls_and_cancels_on_leave() {
    let (sink, events) = test_sink();
    let prefs = Arc::new(Mutex::new(MicPrefs::default()));
    let (ctl_tx, mut ctl_rx) = mpsc::unbounded_channel();
    let (done_tx, done_rx) = oneshot::channel::<u32>();

    let task = tokio::spawn({
        let sink = sink.clone();
        let prefs = prefs.clone();
        async move {
            await_with_offline_ctl(
                async move { done_rx.await.unwrap() },
                &mut ctl_rx,
                &sink,
                &prefs,
            )
            .await
        }
    });

    let (mute_tx, mute_rx) = oneshot::channel();
    ctl_tx.send(Ctl::Mute(true, mute_tx)).unwrap();
    mute_rx.await.unwrap().unwrap();

    let (deaf_tx, deaf_rx) = oneshot::channel();
    ctl_tx.send(Ctl::Deafen(true, deaf_tx)).unwrap();
    deaf_rx.await.unwrap().unwrap();

    ctl_tx.send(Ctl::Master(70)).unwrap();
    done_tx.send(42).unwrap();
    assert_eq!(task.await.unwrap(), Some(42));

    let p = prefs_get(&prefs);
    assert!(p.muted);
    assert!(p.deafen.on());
    assert_eq!(p.master, 70);
    {
        let evs = events.lock().unwrap();
        assert!(evs.iter().any(|e| matches!(
            e,
            VoiceEvent::Mic {
                status: MicStatus::Muted,
                muted: true,
                ..
            }
        )));
        assert!(
            evs.iter()
                .any(|e| matches!(e, VoiceEvent::Output { deafened: true, .. }))
        );
    }

    let (leave_tx, mut leave_rx) = mpsc::unbounded_channel();
    leave_tx.send(Ctl::Leave).unwrap();
    let res =
        await_with_offline_ctl(std::future::pending::<()>(), &mut leave_rx, &sink, &prefs).await;
    assert_eq!(res, None);

    let (ready_ctl_tx, mut ready_ctl_rx) = mpsc::unbounded_channel();
    ready_ctl_tx.send(Ctl::Master(80)).unwrap();
    let ready_res =
        await_with_offline_ctl(std::future::ready(7u32), &mut ready_ctl_rx, &sink, &prefs).await;
    assert_eq!(ready_res, Some(7));
    assert_eq!(prefs_get(&prefs).master, 80);
}

#[derive(Clone, Copy)]
enum TestJoinEv {
    Other,
    Joined,
    Err(i32),
    ConnState(i32, i32),
}

fn classify_test_join_ev(ev: TestJoinEv) -> Option<JoinWait> {
    match ev {
        TestJoinEv::Joined => Some(JoinWait::Ready),
        TestJoinEv::Err(code) => Some(JoinWait::Failed(format!("Agora 错误 {code}"))),
        TestJoinEv::ConnState(5, reason) => {
            Some(JoinWait::Lost(format!("Agora 连接失败：{reason}")))
        }
        TestJoinEv::Other | TestJoinEv::ConnState(_, _) => None,
    }
}

#[tokio::test]
async fn wait_for_join_processes_simultaneous_controls_and_leave() {
    let (sink, events) = test_sink();
    let prefs = Arc::new(Mutex::new(MicPrefs::default()));
    let (ctl_tx, mut ctl_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();

    let task = tokio::spawn({
        let sink = sink.clone();
        let prefs = prefs.clone();
        async move {
            let res = wait_for_join(
                &mut ev_rx,
                Duration::from_secs(5),
                &mut ctl_rx,
                &sink,
                &prefs,
                classify_test_join_ev,
            )
            .await;
            (res, ctl_rx, ev_rx)
        }
    });

    ev_tx.send(TestJoinEv::Other).unwrap();
    let (deaf_tx, deaf_rx) = oneshot::channel();
    ctl_tx.send(Ctl::Deafen(true, deaf_tx)).unwrap();
    deaf_rx.await.unwrap().unwrap();

    let (mute_tx, mut mute_rx) = oneshot::channel();
    ctl_tx.send(Ctl::Master(55)).unwrap();
    ctl_tx.send(Ctl::Mute(true, mute_tx)).unwrap();
    ev_tx.send(TestJoinEv::Joined).unwrap();

    let (res, mut ctl_rx, mut ev_rx) = task.await.unwrap();
    assert_eq!(res, JoinWait::Ready);
    assert!(mute_rx.try_recv().unwrap().is_ok());
    let p = prefs_get(&prefs);
    assert!(p.muted);
    assert!(p.deafen.on());
    assert_eq!(p.master, 55);
    assert!(events.lock().unwrap().iter().any(|e| matches!(
        e,
        VoiceEvent::Mic {
            status: MicStatus::Muted,
            muted: true,
            ..
        }
    )));

    ctl_tx.send(Ctl::Leave).unwrap();
    ev_tx.send(TestJoinEv::Joined).unwrap();
    let leave_res = wait_for_join(
        &mut ev_rx,
        Duration::from_secs(5),
        &mut ctl_rx,
        &sink,
        &prefs,
        classify_test_join_ev,
    )
    .await;
    assert_eq!(leave_res, JoinWait::Left);
}

#[tokio::test]
async fn wait_for_join_handles_timeout_close_error_and_failed_state() {
    let (sink, _) = test_sink();
    let prefs = Arc::new(Mutex::new(MicPrefs::default()));
    let (_ctl_tx, mut ctl_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();

    ev_tx.send(TestJoinEv::ConnState(2, 0)).unwrap();
    let timed_out = wait_for_join(
        &mut ev_rx,
        Duration::from_millis(20),
        &mut ctl_rx,
        &sink,
        &prefs,
        classify_test_join_ev,
    )
    .await;
    assert_eq!(timed_out, JoinWait::Lost("加入 Agora 语音频道超时".into()));

    ev_tx.send(TestJoinEv::ConnState(5, 11)).unwrap();
    let state_failed = wait_for_join(
        &mut ev_rx,
        Duration::from_secs(5),
        &mut ctl_rx,
        &sink,
        &prefs,
        classify_test_join_ev,
    )
    .await;
    assert_eq!(state_failed, JoinWait::Lost("Agora 连接失败：11".into()));

    ev_tx.send(TestJoinEv::Err(17)).unwrap();
    let err_res = wait_for_join(
        &mut ev_rx,
        Duration::from_secs(5),
        &mut ctl_rx,
        &sink,
        &prefs,
        classify_test_join_ev,
    )
    .await;
    assert_eq!(err_res, JoinWait::Failed("Agora 错误 17".into()));

    drop(ev_tx);
    let closed = wait_for_join(
        &mut ev_rx,
        Duration::from_secs(5),
        &mut ctl_rx,
        &sink,
        &prefs,
        classify_test_join_ev,
    )
    .await;
    assert_eq!(closed, JoinWait::Lost("Agora 事件通道中断".into()));
}

#[cfg(windows)]
#[test]
fn classify_join_event_maps_joined_error_and_failed_state() {
    use super::connect::classify_join_event;
    use crate::share::bridge::agora::VoiceEvent as AgoraEvent;

    assert_eq!(
        classify_join_event(&AgoraEvent::Joined(1)),
        Some(JoinWait::Ready)
    );
    assert_eq!(
        classify_join_event(&AgoraEvent::Error(17)),
        Some(JoinWait::Failed("Agora 错误 17".into()))
    );
    assert_eq!(
        classify_join_event(&AgoraEvent::ConnectionState {
            state: 5,
            reason: 9,
        }),
        Some(JoinWait::Lost("Agora 连接失败：9".into()))
    );
    assert_eq!(
        classify_join_event(&AgoraEvent::ConnectionState {
            state: 3,
            reason: 0,
        }),
        None
    );
    assert_eq!(classify_join_event(&AgoraEvent::UserJoined(7)), None);
}

struct Resource(Arc<AtomicBool>);

impl Drop for Resource {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

struct SlowDropResource {
    dropped: Arc<AtomicBool>,
    entered: Option<oneshot::Sender<()>>,
    wait: std::sync::mpsc::Receiver<()>,
}

impl Drop for SlowDropResource {
    fn drop(&mut self) {
        if let Some(tx) = self.entered.take() {
            let _ = tx.send(());
        }
        let _ = self.wait.recv();
        self.dropped.store(true, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn cancelled_voice_join_is_reaped_before_the_next_join() {
    let lane = Arc::new(VoiceNativeLane::new());
    let dropped = Arc::new(AtomicBool::new(false));
    let old = dropped.clone();
    let (entered, running) = oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let (sink, _) = test_sink();
    let prefs = Arc::new(Mutex::new(MicPrefs::default()));
    let (ctl_tx, mut ctl_rx) = mpsc::unbounded_channel();

    let first_lane = lane.clone();
    let first_task = tokio::spawn(async move {
        await_with_offline_ctl(
            first_lane.start(move || {
                let _ = entered.send(());
                wait.recv().unwrap();
                Resource(old)
            }),
            &mut ctl_rx,
            &sink,
            &prefs,
        )
        .await
    });

    running.await.unwrap();
    ctl_tx.send(Ctl::Leave).unwrap();
    assert!(first_task.await.unwrap().is_none());

    let next_lane = lane.clone();
    let next_task = tokio::spawn(async move {
        next_lane
            .start(move || dropped.load(Ordering::SeqCst))
            .await
    });
    tokio::task::yield_now().await;
    release.send(()).unwrap();

    let next_res = tokio::time::timeout(Duration::from_secs(2), next_task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(next_res, Some(true));
}

#[tokio::test]
async fn waiting_voice_join_can_be_cancelled_without_running() {
    let lane = Arc::new(VoiceNativeLane::new());
    let (entered, running) = oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let first_lane = lane.clone();
    let first = tokio::spawn(async move {
        first_lane
            .start(move || {
                let _ = entered.send(());
                wait.recv().unwrap();
            })
            .await
    });
    running.await.unwrap();

    let ran = Arc::new(AtomicBool::new(false));
    let called = ran.clone();
    let (sink, _) = test_sink();
    let prefs = Arc::new(Mutex::new(MicPrefs::default()));
    let (ctl_tx, mut ctl_rx) = mpsc::unbounded_channel();
    let mut second = std::pin::pin!(await_with_offline_ctl(
        lane.start(move || {
            called.store(true, Ordering::SeqCst);
        }),
        &mut ctl_rx,
        &sink,
        &prefs,
    ));
    assert!(
        tokio::time::timeout(Duration::from_millis(10), &mut second)
            .await
            .is_err()
    );
    ctl_tx.send(Ctl::Leave).unwrap();
    assert!(second.await.is_none());

    release.send(()).unwrap();
    assert_eq!(first.await.unwrap(), Some(()));
    assert_eq!(lane.start(|| ()).await, Some(()));
    assert!(!ran.load(Ordering::SeqCst));
}

#[tokio::test]
async fn retired_voice_drops_before_next_join_starts() {
    let lane = VoiceNativeLane::new();
    let dropped = Arc::new(AtomicBool::new(false));
    let dropped_check = dropped.clone();
    let (entered_tx, entered_rx) = oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let res = SlowDropResource {
        dropped: dropped.clone(),
        entered: Some(entered_tx),
        wait: release_rx,
    };

    assert!(!lane.retire_wait(res, Duration::from_millis(20)).await);
    entered_rx.await.unwrap();

    let mut next = std::pin::pin!(lane.start(move || dropped.load(Ordering::SeqCst)));
    assert!(
        tokio::time::timeout(Duration::from_millis(20), &mut next)
            .await
            .is_err()
    );
    assert!(!dropped_check.load(Ordering::SeqCst));

    release_tx.send(()).unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), next)
            .await
            .unwrap(),
        Some(true)
    );
}

#[tokio::test]
async fn teardown_with_stuck_devices_and_slow_exit_fits_leave_timeout() {
    let t0 = Instant::now();
    let exit_started = Arc::new(Mutex::new(None::<Duration>));
    let started_clone = exit_started.clone();

    teardown_resources(
        std::future::ready(()),
        Some(crate::audio::capture::Capture::stuck()),
        Some(crate::audio::output::Playback::stuck()),
        async move {
            *started_clone.lock().unwrap() = Some(t0.elapsed());
            let _ = exit_room_timeout(std::future::pending::<Result<(), &str>>()).await;
        },
    )
    .await;

    let took = t0.elapsed();
    let exit_at = exit_started.lock().unwrap().unwrap();
    assert!(exit_at < Duration::from_millis(100), "{exit_at:?}");
    assert!(took >= Duration::from_millis(1900), "{took:?}");
    assert!(took < crate::voice::LEAVE_TIMEOUT, "{took:?}");
}
