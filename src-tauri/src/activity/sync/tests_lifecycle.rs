use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use tokio::sync::watch;

use super::kook::{KookAuthState, KookClient, KookSink};
use super::oopz::{OopzClient, OopzCreds, OopzSink};
use super::test_support::{
    MockKookClient, MockOopzClient, kook_games_json, kook_ready, lol_proc, oopz_creds,
    oopz_games_json, song,
};
use super::{
    ActiveGameProcesses, ActivityStatus, PlatformOutcome, SinkSyncResult, apply_sync_status,
    bump_gen, collect_or_skip, join_bounded, run_bounded, run_cancelable,
};
use crate::activity::collector::SystemSnapshot;
use crate::activity::store::ActivityPrefs;
use crate::error::{AppError, AppResult};

fn outcome(
    gen_tx: &watch::Sender<u64>,
    start_gen: u64,
    result: Option<SinkSyncResult>,
) -> PlatformOutcome<'_> {
    PlatformOutcome {
        gen_tx,
        start_gen,
        result,
    }
}

fn game_res(game: &str, proc_name: &str) -> SinkSyncResult {
    SinkSyncResult {
        matched_game: Some(game.into()),
        published_game_process: Some(proc_name.into()),
        published: Some(format!("正在玩 {game}")),
    }
}

#[tokio::test]
async fn single_snapshot_feeds_both_sinks_and_preserves_detected_game() {
    let kook_client = MockKookClient::with_games(json!([]));
    let oopz_client = MockOopzClient::with_catalog(oopz_games_json());
    oopz_client
        .next_save_err
        .lock()
        .unwrap()
        .push_back(AppError::Other("temp".into()));
    let mut kook = KookSink::default();
    let mut oopz = OopzSink::default();
    let prefs = ActivityPrefs::default();
    let snap = SystemSnapshot {
        processes: vec![lol_proc()],
        music: Some(song("晴天", "周杰伦")),
    };
    let t0 = Instant::now();

    let (kr, or) = tokio::join!(
        kook.sync_with(kook_ready("t1", "s1"), prefs, &[], &snap, t0, |_| Ok(
            kook_client.clone()
        )),
        oopz.sync_with(
            Some(oopz_creds("u1", "sig1")),
            prefs,
            &[],
            &[],
            &snap,
            t0,
            |_| Ok(oopz_client.clone())
        )
    );
    let status = Mutex::new(ActivityStatus::default());
    let active_procs = Mutex::new(ActiveGameProcesses::default());
    let (kook_gen, _) = watch::channel(0u64);
    let (oopz_gen, _) = watch::channel(0u64);
    apply_sync_status(
        &status,
        &active_procs,
        &snap,
        outcome(&kook_gen, 0, Some(kr)),
        outcome(&oopz_gen, 0, Some(or)),
    );
    let st = status.lock().unwrap().clone();
    assert_eq!(st.detected_game.as_deref(), Some("英雄联盟"));
    assert_eq!(st.detected_music.as_deref(), Some("晴天 - 周杰伦"));
    assert_eq!(st.kook_published.as_deref(), Some("正在听 晴天"));
    assert_eq!(st.oopz_published, None);
    assert_eq!(
        *active_procs.lock().unwrap(),
        ActiveGameProcesses::default()
    );
}

#[tokio::test]
async fn clear_is_concurrent_and_bounded_by_timeout() {
    let kook_client = MockKookClient::with_games(kook_games_json());
    let oopz_client = MockOopzClient::with_catalog(oopz_games_json());
    let mut kook = KookSink::default();
    let mut oopz = OopzSink::default();
    let prefs = ActivityPrefs::default();
    let snap = SystemSnapshot {
        processes: vec![lol_proc()],
        music: None,
    };
    let t0 = Instant::now();
    let _ = kook
        .sync_with(kook_ready("t1", "s1"), prefs, &[], &snap, t0, |_| {
            Ok(kook_client.clone())
        })
        .await;
    let _ = oopz
        .sync_with(
            Some(oopz_creds("u1", "sig1")),
            prefs,
            &[],
            &[],
            &snap,
            t0,
            |_| Ok(oopz_client.clone()),
        )
        .await;

    *kook_client.delay.lock().unwrap() = Some(Duration::from_secs(5));
    let start = Instant::now();
    let (kook_ok, oopz_ok) = join_bounded(
        Duration::from_millis(80),
        kook.clear_with(kook_ready("t1", "s1"), |_| Ok(kook_client.clone())),
        oopz.clear_with(Some(oopz_creds("u1", "sig1")), |_| Ok(oopz_client.clone())),
    )
    .await;
    assert!(!kook_ok && oopz_ok && start.elapsed() < Duration::from_secs(1));
    assert!(oopz_client.calls().iter().any(|c| c == "save:GAME::none::"));
    assert!(
        !run_bounded(Duration::from_millis(50), async {
            tokio::time::sleep(Duration::from_secs(5)).await;
        })
        .await
    );
}

#[tokio::test]
async fn collect_or_skip_preserves_first_seen_and_skips_remote_clear_on_timeout_or_panic() {
    let mut first_seen = HashMap::from([("leagueclientux".to_owned(), 1234i64)]);
    let (_stop_tx, mut stop_rx) = watch::channel(false);
    let active = ActivityPrefs::default();

    let timed_out = collect_or_skip(
        &mut first_seen,
        active,
        Duration::from_millis(40),
        &mut stop_rx,
        |map, _, _| {
            map.insert("other".into(), 9999);
            std::thread::sleep(Duration::from_millis(250));
            SystemSnapshot::default()
        },
    )
    .await;
    assert_eq!(timed_out, Some(None));
    assert_eq!(first_seen.get("leagueclientux"), Some(&1234));
    assert!(!first_seen.contains_key("other"));

    let panicked = collect_or_skip(
        &mut first_seen,
        active,
        Duration::from_secs(2),
        &mut stop_rx,
        |map, _, _| {
            map.clear();
            panic!("boom");
        },
    )
    .await;
    assert_eq!(panicked, Some(None));
    assert_eq!(first_seen.get("leagueclientux"), Some(&1234));

    let inactive = ActivityPrefs {
        enabled: false,
        detect_game: true,
        detect_music: true,
    };
    let cleared = collect_or_skip(
        &mut first_seen,
        inactive,
        Duration::from_secs(1),
        &mut stop_rx,
        |_, _, _| panic!("must not collect when inactive"),
    )
    .await;
    assert_eq!(cleared, Some(Some(SystemSnapshot::default())));
    assert!(first_seen.is_empty());
}

#[tokio::test]
async fn platform_cancel_interrupts_slow_sync_allows_clear_and_keeps_cleared_status() {
    let kook_client = MockKookClient::with_games(kook_games_json());
    *kook_client.delay.lock().unwrap() = Some(Duration::from_secs(5));
    let kook = Arc::new(tokio::sync::Mutex::new(KookSink::default()));
    let (kook_gen, _) = watch::channel(0u64);
    let (oopz_gen, _) = watch::channel(0u64);
    let status = Arc::new(Mutex::new(ActivityStatus {
        detected_game: Some("英雄联盟".into()),
        detected_music: None,
        kook_published: Some("正在玩 英雄联盟".into()),
        oopz_published: Some("正在玩 英雄联盟".into()),
    }));
    let active_procs = Mutex::new(ActiveGameProcesses::default());

    let mut kook_rx = kook_gen.subscribe();
    let kook_start = *kook_rx.borrow_and_update();
    let kook_clone = Arc::clone(&kook);
    let client_clone = Arc::clone(&kook_client);
    let snap = SystemSnapshot {
        processes: vec![lol_proc()],
        music: None,
    };
    let prefs = ActivityPrefs::default();
    let t0 = Instant::now();

    let sync_task = tokio::spawn(async move {
        run_cancelable(&mut kook_rx, async {
            let mut sink = kook_clone.lock().await;
            sink.sync_with(kook_ready("t1", "s1"), prefs, &[], &snap, t0, |_| {
                Ok(client_clone.clone())
            })
            .await
        })
        .await
    });

    tokio::time::sleep(Duration::from_millis(60)).await;
    *kook_client.delay.lock().unwrap() = None;
    let start = Instant::now();
    bump_gen(&kook_gen);
    let cleared = run_bounded(Duration::from_millis(500), async {
        let mut sink = kook.lock().await;
        sink.clear_with(kook_ready("t1", "s1"), |_| Ok(kook_client.clone()))
            .await;
    })
    .await;
    status.lock().unwrap().kook_published = None;

    assert!(cleared && start.elapsed() < Duration::from_millis(400));
    let sync_res = sync_task.await.unwrap();
    assert_eq!(sync_res, None);
    assert!(kook_client.calls().iter().any(|c| c == "game:0:s1"));

    apply_sync_status(
        &status,
        &active_procs,
        &SystemSnapshot::default(),
        outcome(&kook_gen, kook_start, sync_res),
        outcome(&oopz_gen, 0, Some(game_res("英雄联盟", "leagueclientux"))),
    );
    assert_eq!(status.lock().unwrap().kook_published, None);
    assert_eq!(
        status.lock().unwrap().oopz_published.as_deref(),
        Some("正在玩 英雄联盟")
    );
    assert_eq!(
        *active_procs.lock().unwrap(),
        ActiveGameProcesses {
            kook: None,
            oopz: Some("leagueclientux".into()),
        }
    );
}

#[test]
fn apply_sync_status_isolates_platform_active_slots_and_cancelled_gen() {
    let (kook_gen, _) = watch::channel(0u64);
    let (oopz_gen, _) = watch::channel(0u64);
    let status = Mutex::new(ActivityStatus {
        detected_game: Some("英雄联盟".into()),
        detected_music: None,
        kook_published: None,
        oopz_published: None,
    });
    let active_procs = Mutex::new(ActiveGameProcesses {
        kook: None,
        oopz: Some("old".into()),
    });
    bump_gen(&kook_gen);
    apply_sync_status(
        &status,
        &active_procs,
        &SystemSnapshot::default(),
        outcome(&kook_gen, 0, Some(game_res("英雄联盟", "kook_stale"))),
        outcome(&oopz_gen, 0, Some(game_res("英雄联盟", "leagueclientux"))),
    );
    let final_st = status.lock().unwrap().clone();
    assert_eq!(final_st.kook_published, None);
    assert_eq!(final_st.oopz_published.as_deref(), Some("正在玩 英雄联盟"));
    assert_eq!(final_st.detected_game.as_deref(), Some("英雄联盟"));
    let active = active_procs.lock().unwrap().clone();
    assert_eq!(active.kook, None);
    assert_eq!(active.oopz.as_deref(), Some("leagueclientux"));
    assert!(active.to_set().contains("leagueclientux"));
}

#[tokio::test]
async fn kook_temporary_disconnect_preserves_catalog_client_and_401_breaker() {
    let client = MockKookClient::with_games(kook_games_json());
    let builds = AtomicUsize::new(0);
    let make = |_tok: &str| -> AppResult<Arc<dyn KookClient>> {
        builds.fetch_add(1, Ordering::SeqCst);
        Ok(client.clone())
    };
    let mut sink = KookSink::default();
    let prefs = ActivityPrefs::default();
    let snap = SystemSnapshot {
        processes: vec![lol_proc()],
        music: None,
    };
    let t0 = Instant::now();

    let r1 = sink
        .sync_with(kook_ready("t1", "s1"), prefs, &[], &snap, t0, make)
        .await;
    assert_eq!(r1.published.as_deref(), Some("正在玩 英雄联盟"));
    assert_eq!(builds.load(Ordering::SeqCst), 1);
    assert_eq!(client.calls().iter().filter(|c| *c == "games").count(), 1);

    let r_disc = sink
        .sync_with(
            KookAuthState::Disconnected { token: "t1".into() },
            prefs,
            &[],
            &snap,
            t0,
            make,
        )
        .await;
    assert_eq!(r_disc.published, None);

    let r_reconn = sink
        .sync_with(kook_ready("t1", "s2"), prefs, &[], &snap, t0, make)
        .await;
    assert_eq!(r_reconn.published.as_deref(), Some("正在玩 英雄联盟"));
    assert_eq!(builds.load(Ordering::SeqCst), 1);
    assert_eq!(client.calls().iter().filter(|c| *c == "games").count(), 1);
    assert!(client.calls().iter().any(|c| c == "game:3:s2"));

    client
        .next_game_err
        .lock()
        .unwrap()
        .push_back(AppError::Unauthorized("expired".into()));
    let _ = sink
        .sync_with(kook_ready("t1", "s3"), prefs, &[], &snap, t0, make)
        .await;
    let calls_at_401 = client.calls().len();

    sink.on_disconnected("t1");
    let r_still_blocked = sink
        .sync_with(kook_ready("t1", "s4"), prefs, &[], &snap, t0, make)
        .await;
    assert_eq!(r_still_blocked.published, None);
    assert_eq!(client.calls().len(), calls_at_401);

    sink.on_disconnected("t2");
    let r_switched = sink
        .sync_with(kook_ready("t2", "s5"), prefs, &[], &snap, t0, make)
        .await;
    assert_eq!(r_switched.published.as_deref(), Some("正在玩 英雄联盟"));
    assert_eq!(builds.load(Ordering::SeqCst), 2);
    assert_eq!(client.calls().iter().filter(|c| *c == "games").count(), 2);

    let _ = sink
        .sync_with(KookAuthState::LoggedOut, prefs, &[], &snap, t0, make)
        .await;
    let _ = sink
        .sync_with(kook_ready("t2", "s6"), prefs, &[], &snap, t0, make)
        .await;
    assert_eq!(builds.load(Ordering::SeqCst), 3);
    assert_eq!(client.calls().iter().filter(|c| *c == "games").count(), 3);
}

async fn kook_pub(s: &mut KookSink, a: KookAuthState, c: &Arc<MockKookClient>) -> Option<String> {
    let snap = SystemSnapshot {
        processes: vec![lol_proc()],
        music: None,
    };
    s.sync_with(
        a,
        ActivityPrefs::default(),
        &[],
        &snap,
        Instant::now(),
        |_| Ok(c.clone()),
    )
    .await
    .published
}

async fn oopz_pub(
    s: &mut OopzSink,
    a: Option<OopzCreds>,
    c: &Arc<MockOopzClient>,
) -> Option<String> {
    let snap = SystemSnapshot {
        processes: vec![lol_proc()],
        music: None,
    };
    s.sync_with(
        a,
        ActivityPrefs::default(),
        &[],
        &[],
        &snap,
        Instant::now(),
        |_| Ok(c.clone()),
    )
    .await
    .published
}

#[tokio::test]
async fn kook_clear_aligns_identity_suppresses_reentry_and_recovers() {
    let want = Some("正在玩 英雄联盟".to_owned());
    let c0 = MockKookClient::with_games(kook_games_json());
    let mut cold = KookSink::default();
    cold.clear_with(kook_ready("t1", "s1"), |_| Ok(c0.clone()))
        .await;
    assert_eq!(kook_pub(&mut cold, kook_ready("t1", "s1"), &c0).await, None);
    assert_eq!(c0.calls(), Vec::<String>::new());

    let c1 = MockKookClient::with_games(kook_games_json());
    let c2 = MockKookClient::with_games(kook_games_json());
    let mut sw = KookSink::default();
    assert_eq!(kook_pub(&mut sw, kook_ready("t1", "s1"), &c1).await, want);
    sw.clear_with(kook_ready("t2", "s2"), |_| Ok(c2.clone()))
        .await;
    assert_eq!(kook_pub(&mut sw, kook_ready("t2", "s2"), &c2).await, None);
    assert_eq!(c2.calls(), Vec::<String>::new());

    let c3 = MockKookClient::with_games(kook_games_json());
    let mut s3 = KookSink::default();
    let _ = kook_pub(&mut s3, kook_ready("t1", "s1"), &c3).await;
    s3.clear_with(kook_ready("t1", "s1"), |_| Ok(c3.clone()))
        .await;
    assert!(c3.calls().iter().any(|c| c == "game:0:s1"));
    let n = c3.calls().len();
    assert_eq!(kook_pub(&mut s3, kook_ready("t1", "s1"), &c3).await, None);
    assert_eq!(c3.calls().len(), n);
    assert_eq!(kook_pub(&mut s3, kook_ready("t1", "s2"), &c3).await, want);
    s3.clear_with(kook_ready("t1", "s2"), |_| Ok(c3.clone()))
        .await;
    let _ = kook_pub(&mut s3, KookAuthState::LoggedOut, &c3).await;
    assert_eq!(kook_pub(&mut s3, kook_ready("t1", "s2"), &c3).await, want);
}

#[tokio::test]
async fn oopz_clear_aligns_identity_suppresses_reentry_and_recovers() {
    let want = Some("正在玩 英雄联盟".to_owned());
    let c0 = MockOopzClient::with_catalog(oopz_games_json());
    let mut cold = OopzSink::default();
    cold.clear_with(Some(oopz_creds("u1", "sig1")), |_| Ok(c0.clone()))
        .await;
    assert_eq!(
        oopz_pub(&mut cold, Some(oopz_creds("u1", "sig1")), &c0).await,
        None
    );
    assert_eq!(c0.calls(), Vec::<String>::new());

    let c1 = MockOopzClient::with_catalog(oopz_games_json());
    let c2 = MockOopzClient::with_catalog(oopz_games_json());
    let mut sw = OopzSink::default();
    assert_eq!(
        oopz_pub(&mut sw, Some(oopz_creds("u1", "sig1")), &c1).await,
        want
    );
    sw.clear_with(Some(oopz_creds("u2", "sig2")), |_| Ok(c2.clone()))
        .await;
    assert_eq!(
        oopz_pub(&mut sw, Some(oopz_creds("u2", "sig2")), &c2).await,
        None
    );
    assert_eq!(c2.calls(), Vec::<String>::new());

    let c3 = MockOopzClient::with_catalog(oopz_games_json());
    let builds = AtomicUsize::new(0);
    let make = |_c: &OopzCreds| -> AppResult<Arc<dyn OopzClient>> {
        builds.fetch_add(1, Ordering::SeqCst);
        Ok(c3.clone())
    };
    let mut s3 = OopzSink::default();
    let _ = oopz_pub(&mut s3, Some(oopz_creds("u1", "sig1")), &c3).await;
    let mut dev2 = oopz_creds("u1", "sig1");
    dev2.device_id = "dev-2".into();
    s3.clear_with(Some(dev2.clone()), make).await;
    assert_eq!(builds.load(Ordering::SeqCst), 1);
    assert!(c3.calls().iter().any(|c| c == "save:GAME::none::"));
    let n = c3.calls().len();
    assert_eq!(oopz_pub(&mut s3, Some(dev2), &c3).await, None);
    assert_eq!(c3.calls().len(), n);
    assert_eq!(
        oopz_pub(&mut s3, Some(oopz_creds("u1", "sig2")), &c3).await,
        want
    );
    s3.clear_with(Some(oopz_creds("u1", "sig2")), |_| Ok(c3.clone()))
        .await;
    let _ = oopz_pub(&mut s3, None, &c3).await;
    assert_eq!(
        oopz_pub(&mut s3, Some(oopz_creds("u1", "sig2")), &c3).await,
        want
    );
}
