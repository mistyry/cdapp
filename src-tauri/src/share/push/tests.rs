use std::time::Duration;

use tokio::sync::oneshot;

use super::super::bridge::Vendor;
use super::driver::{Push, RoomAction, release, room_action};
use super::recovery::{
    LIVE_VENDOR_TEST_LOCK, MAX_RESUMES, REBUILD_GRACE, Resumes, Voice, clear_live_vendor,
    set_live_vendor, until_voice_ends,
};
use super::{ShareEvent, VoiceEnded, live_vendor};
use crate::error::{AppError, AppResult};

#[test]
fn events_use_camel_case_fields() {
    let v = serde_json::to_value(ShareEvent::Tier {
        resolution: 1080,
        frame_rate: 60,
        width: 1920,
        height: 1080,
    })
    .unwrap();
    assert_eq!(v["kind"], "tier");
    assert_eq!(v["frameRate"], 60);
    let v = serde_json::to_value(ShareEvent::Live {
        width: 1280,
        height: 720,
        watchable: true,
    })
    .unwrap();
    assert_eq!(v["kind"], "live");
    assert_eq!(v["watchable"], true);
}

fn fused(f: impl std::future::Future<Output = ()> + Send + 'static) -> Voice {
    use futures_util::FutureExt;
    let v: VoiceEnded = Box::pin(f);
    v.fuse()
}

#[tokio::test]
async fn startup_ends_when_voice_ends() {
    let mut voice = fused(tokio::time::sleep(std::time::Duration::from_millis(20)));
    let t = std::time::Instant::now();
    let r = until_voice_ends(&mut voice, std::future::pending::<AppResult<()>>()).await;
    assert!(t.elapsed() < std::time::Duration::from_secs(1));
    assert_eq!(r.unwrap_err().to_string(), "已退出语音频道");
    let mut voice = fused(std::future::pending());
    assert_eq!(
        until_voice_ends(&mut voice, async { Ok(7) }).await.unwrap(),
        7
    );
}

fn broken() -> AppError {
    AppError::Other("分享连接已断开：-10003".into())
}

#[tokio::test(start_paused = true)]
async fn voice_ended_after_rebuild_ends_share() {
    let (tx, mut rebuilt) = tokio::sync::watch::channel((0u64, false));
    let mut resumes = Resumes::new(&mut rebuilt);
    tx.send((1, false)).unwrap();
    let mut voice = fused(async {});
    let (_stop_tx, mut stop) = oneshot::channel();
    let r = until_voice_ends(&mut voice, std::future::pending::<AppResult<()>>()).await;
    let e = r.unwrap_err();
    let r = resumes
        .recover(e, &mut rebuilt, &mut voice, &mut stop, |_, _| {
            panic!("不应恢复")
        })
        .await;
    assert_eq!(r.unwrap_err().to_string(), "已退出语音频道");
}

#[tokio::test(start_paused = true)]
async fn voice_ending_during_grace_ends_share() {
    let (_tx, mut rebuilt) = tokio::sync::watch::channel((0u64, false));
    let mut resumes = Resumes::new(&mut rebuilt);
    let mut voice = fused(tokio::time::sleep(Duration::from_secs(1)));
    let (_stop_tx, mut stop) = oneshot::channel();
    let r = resumes
        .recover(broken(), &mut rebuilt, &mut voice, &mut stop, |_, _| {
            panic!("不应恢复")
        })
        .await;
    assert_eq!(r.unwrap_err().to_string(), "已退出语音频道");
}

#[tokio::test(start_paused = true)]
async fn stop_during_grace_returns_at_once() {
    let (_tx, mut rebuilt) = tokio::sync::watch::channel((0u64, false));
    let mut resumes = Resumes::new(&mut rebuilt);
    let mut voice = fused(std::future::pending());
    let (stop_tx, mut stop) = oneshot::channel();
    let t = tokio::time::Instant::now();
    let r = tokio::join!(
        resumes.recover(broken(), &mut rebuilt, &mut voice, &mut stop, |_, _| {
            panic!("不应恢复")
        }),
        async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            stop_tx.send(()).unwrap();
        }
    )
    .0;
    assert!(!r.unwrap());
    assert!(t.elapsed() < REBUILD_GRACE);
}

#[tokio::test(start_paused = true)]
async fn plain_error_ends_after_grace() {
    let (_tx, mut rebuilt) = tokio::sync::watch::channel((0u64, false));
    let mut resumes = Resumes::new(&mut rebuilt);
    let mut voice = fused(std::future::pending());
    let (_stop_tx, mut stop) = oneshot::channel();
    let t = tokio::time::Instant::now();
    let r = resumes
        .recover(broken(), &mut rebuilt, &mut voice, &mut stop, |_, _| {
            panic!("不应恢复")
        })
        .await;
    assert_eq!(r.unwrap_err().to_string(), broken().to_string());
    assert!(t.elapsed() >= REBUILD_GRACE);
}

#[tokio::test(start_paused = true)]
async fn plain_error_after_quiet_rebuild_is_not_resumed() {
    let (tx, mut rebuilt) = tokio::sync::watch::channel((0u64, false));
    let mut resumes = Resumes::new(&mut rebuilt);
    tx.send((0, true)).unwrap();
    resumes.sync(&mut rebuilt);
    assert_eq!(resumes.seen, 0);
    tx.send((1, false)).unwrap();
    resumes.sync(&mut rebuilt);
    assert_eq!(resumes.seen, 1);
    let mut voice = fused(std::future::pending());
    let (_stop_tx, mut stop) = oneshot::channel();
    let t = tokio::time::Instant::now();
    let r = resumes
        .recover(broken(), &mut rebuilt, &mut voice, &mut stop, |_, _| {
            panic!("不应恢复")
        })
        .await;
    assert_eq!(r.unwrap_err().to_string(), broken().to_string());
    assert!(t.elapsed() >= REBUILD_GRACE);
}

#[tokio::test(start_paused = true)]
async fn resumes_after_rebuild() {
    let (tx, mut rebuilt) = tokio::sync::watch::channel((0u64, false));
    let mut resumes = Resumes::new(&mut rebuilt);
    let mut voice = fused(std::future::pending());
    let (_stop_tx, mut stop) = oneshot::channel();
    let mut notified = 0;
    tx.send((0, true)).unwrap();
    let r = tokio::join!(
        resumes.recover(broken(), &mut rebuilt, &mut voice, &mut stop, |_, n| {
            notified = n;
        }),
        async {
            tokio::time::sleep(Duration::from_secs(2)).await;
            tx.send((1, false)).unwrap();
        }
    )
    .0;
    assert!(r.unwrap());
    assert_eq!(notified, 1);
    assert_eq!(resumes.seen, 1);
    for n in 2..=MAX_RESUMES {
        tx.send((u64::from(n), false)).unwrap();
        let r = resumes
            .recover(broken(), &mut rebuilt, &mut voice, &mut stop, |_, _| {})
            .await;
        assert!(r.unwrap());
        assert_eq!(resumes.count, n);
    }
    tx.send((9, false)).unwrap();
    let r = resumes
        .recover(broken(), &mut rebuilt, &mut voice, &mut stop, |_, _| {})
        .await;
    assert_eq!(r.unwrap_err().to_string(), broken().to_string());
}

#[test]
fn release_clears_only_its_own_vendor_when_native_call_owns_live() {
    let _guard = LIVE_VENDOR_TEST_LOCK.blocking_lock();
    let owner = set_live_vendor(Some(Vendor::Agora));
    let mut unrelated = Push::default();
    release(&mut unrelated);
    assert_eq!(live_vendor(), Some(Vendor::Agora));
    let mut push = Push {
        owner: Some(owner),
        ..Push::default()
    };
    release(&mut push);
    assert_eq!(live_vendor(), None);
    let owner = set_live_vendor(Some(Vendor::Agora));
    let next = set_live_vendor(Some(Vendor::Volc));
    let mut old = Push {
        owner: Some(owner),
        ..Push::default()
    };
    release(&mut old);
    assert_eq!(live_vendor(), Some(Vendor::Volc));
    clear_live_vendor(next);
}

#[test]
fn classifies_room_codes() {
    assert_eq!(room_action(0), RoomAction::Ignore);
    assert_eq!(room_action(1), RoomAction::Ignore);
    assert_eq!(room_action(-1000), RoomAction::Renew);
    assert_eq!(room_action(-1010), RoomAction::Renew);
    assert_eq!(room_action(-10008), RoomAction::Renew);
    assert_eq!(room_action(-10009), RoomAction::Renew);
    for code in [-1004, -1006, -1009, -1011, -1084, -10003] {
        assert_eq!(room_action(code), RoomAction::End, "{code}");
    }
}
