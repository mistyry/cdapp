use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::kook::{KookAuthState, KookClient, KookSink};
use super::oopz::{OopzClient, OopzCreds, OopzSink};
use super::test_support::{
    MockKookClient, MockOopzClient, kook_games_json, kook_ready, lol_proc, oopz_creds,
    oopz_games_json, song,
};
use crate::activity::collector::SystemSnapshot;
use crate::activity::store::ActivityPrefs;
use crate::error::{AppError, AppResult};

#[tokio::test]
async fn kook_dedup_reconnect_retry_and_client_reuse() {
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
        music: Some(song("晴天", "周杰伦")),
    };
    let t0 = Instant::now();

    let r1 = sink
        .sync_with(kook_ready("t1", "s1"), prefs, &[], &snap, t0, make)
        .await;
    assert_eq!(r1.matched_game.as_deref(), Some("英雄联盟"));
    assert_eq!(r1.published_game_process.as_deref(), Some("leagueclientux"));
    assert_eq!(r1.published.as_deref(), Some("正在玩 英雄联盟"));

    let r2 = sink
        .sync_with(kook_ready("t1", "s1"), prefs, &[], &snap, t0, make)
        .await;
    assert_eq!(r2.published.as_deref(), Some("正在玩 英雄联盟"));
    assert_eq!(builds.load(Ordering::SeqCst), 1);
    assert_eq!(
        client.calls(),
        vec!["games", "game:3:s1", "music:cloudmusic:周杰伦:晴天:s1"]
    );

    client
        .next_game_err
        .lock()
        .unwrap()
        .push_back(AppError::Other("net".into()));
    let r3 = sink
        .sync_with(
            kook_ready("t1", "s2"),
            ActivityPrefs {
                enabled: true,
                detect_game: true,
                detect_music: false,
            },
            &[],
            &snap,
            t0,
            make,
        )
        .await;
    assert_eq!(r3.matched_game.as_deref(), Some("英雄联盟"));
    assert_eq!(r3.published_game_process, None);
    assert_eq!(r3.published, None);

    let r4 = sink
        .sync_with(
            kook_ready("t1", "s2"),
            ActivityPrefs {
                enabled: true,
                detect_game: true,
                detect_music: false,
            },
            &[],
            &snap,
            t0,
            make,
        )
        .await;
    assert_eq!(r4.published_game_process.as_deref(), Some("leagueclientux"));
    assert_eq!(r4.published.as_deref(), Some("正在玩 英雄联盟"));
    assert_eq!(
        client.calls().iter().filter(|c| *c == "game:3:s2").count(),
        2
    );
}

#[tokio::test]
async fn kook_unauthorized_trips_and_recovers_on_account_switch_or_offline() {
    let client = MockKookClient::with_games(kook_games_json());
    let make = |_tok: &str| -> AppResult<Arc<dyn KookClient>> { Ok(client.clone()) };
    let mut sink = KookSink::default();
    let prefs = ActivityPrefs::default();
    let snap = SystemSnapshot {
        processes: vec![lol_proc()],
        music: None,
    };
    let t0 = Instant::now();

    client
        .next_game_err
        .lock()
        .unwrap()
        .push_back(AppError::Unauthorized("expired".into()));
    let r1 = sink
        .sync_with(kook_ready("t1", "s1"), prefs, &[], &snap, t0, make)
        .await;
    assert_eq!(r1.matched_game.as_deref(), Some("英雄联盟"));
    assert_eq!(r1.published_game_process, None);
    assert_eq!(r1.published, None);

    let calls_after_401 = client.calls().len();
    let r2 = sink
        .sync_with(kook_ready("t1", "s1"), prefs, &[], &snap, t0, make)
        .await;
    assert_eq!(r2.published, None);
    assert_eq!(client.calls().len(), calls_after_401);

    let music_only = ActivityPrefs {
        enabled: true,
        detect_game: false,
        detect_music: true,
    };
    let r3 = sink
        .sync_with(
            kook_ready("t2", "s2"),
            music_only,
            &[],
            &SystemSnapshot {
                processes: Vec::new(),
                music: Some(song("夜曲", "周杰伦")),
            },
            t0,
            make,
        )
        .await;
    assert_eq!(r3.published.as_deref(), Some("正在听 夜曲"));

    let r4 = sink
        .sync_with(KookAuthState::LoggedOut, music_only, &[], &snap, t0, make)
        .await;
    assert_eq!(r4.published, None);
    assert_eq!(r4.matched_game, None);
}

#[tokio::test]
async fn oopz_priority_throttle_unauthorized_and_account_reset() {
    let client = MockOopzClient::with_catalog(oopz_games_json());
    let builds = AtomicUsize::new(0);
    let make = |_c: &OopzCreds| -> AppResult<Arc<dyn OopzClient>> {
        builds.fetch_add(1, Ordering::SeqCst);
        Ok(client.clone())
    };
    let mut sink = OopzSink::default();
    let prefs = ActivityPrefs::default();
    let t0 = Instant::now();
    let both = SystemSnapshot {
        processes: vec![lol_proc()],
        music: Some(song("晴天", "周杰伦")),
    };
    let music_a = SystemSnapshot {
        processes: Vec::new(),
        music: Some(song("晴天", "周杰伦")),
    };
    let music_b = SystemSnapshot {
        processes: Vec::new(),
        music: Some(song("稻香", "周杰伦")),
    };
    let u = |sig: &str| Some(oopz_creds("u1", sig));
    let dt = |secs: u64| t0 + Duration::from_secs(secs);

    let r1 = sink
        .sync_with(u("sig1"), prefs, &[], &[], &both, t0, make)
        .await;
    assert_eq!(r1.matched_game.as_deref(), Some("英雄联盟"));
    assert_eq!(r1.published_game_process.as_deref(), Some("leagueclientux"));
    assert_eq!(r1.published.as_deref(), Some("正在玩 英雄联盟"));
    assert_eq!(builds.load(Ordering::SeqCst), 1);

    let r2 = sink
        .sync_with(u("sig1"), prefs, &[], &[], &music_a, dt(1), make)
        .await;
    assert_eq!(r2.published.as_deref(), Some("正在听 晴天"));
    assert_eq!(r2.published_game_process, None);
    let r3 = sink
        .sync_with(u("sig1"), prefs, &[], &[], &music_b, dt(6), make)
        .await;
    assert_eq!(r3.published.as_deref(), Some("正在听 晴天"));
    let r4 = sink
        .sync_with(u("sig1"), prefs, &[], &[], &music_b, dt(17), make)
        .await;
    assert_eq!(r4.published.as_deref(), Some("正在听 稻香"));
    assert_eq!(builds.load(Ordering::SeqCst), 1);

    client
        .next_save_err
        .lock()
        .unwrap()
        .push_back(AppError::Unauthorized("bad sig".into()));
    let r5 = sink
        .sync_with(u("sig1"), prefs, &[], &[], &both, dt(20), make)
        .await;
    assert_eq!(r5.matched_game.as_deref(), Some("英雄联盟"));
    assert_eq!(r5.published_game_process, None);
    assert_eq!(r5.published, None);

    let count_blocked = client.calls().len();
    let _ = sink
        .sync_with(u("sig1"), prefs, &[], &[], &both, dt(25), make)
        .await;
    assert_eq!(client.calls().len(), count_blocked);

    let r6 = sink
        .sync_with(u("sig2"), prefs, &[], &[], &both, dt(30), make)
        .await;
    assert_eq!(r6.published.as_deref(), Some("正在玩 英雄联盟"));
}

#[test]
fn sanitize_snapshot_for_prefs_clears_disabled_fields() {
    let mut seen = HashMap::from([("leagueclientux".to_owned(), 1i64)]);
    let mk = |enabled, detect_game, detect_music| ActivityPrefs {
        enabled,
        detect_game,
        detect_music,
    };
    let full = || SystemSnapshot {
        processes: vec![lol_proc()],
        music: Some(song("晴天", "周杰伦")),
    };

    let mut s = full();
    super::sanitize_snapshot_for_prefs(&mut seen, mk(true, false, true), &mut s);
    assert!(s.processes.is_empty() && s.music.is_some() && !seen.is_empty());

    let mut s = full();
    super::sanitize_snapshot_for_prefs(&mut seen, mk(true, true, false), &mut s);
    assert!(!s.processes.is_empty() && s.music.is_none());

    let mut s = full();
    super::sanitize_snapshot_for_prefs(&mut seen, mk(false, true, true), &mut s);
    assert!(s.processes.is_empty() && s.music.is_none() && seen.is_empty());
}

#[tokio::test]
async fn kook_take_clear_and_reset_checks_token_ownership_and_logout_clears_stale_sink() {
    let client = MockKookClient::with_games(kook_games_json());
    let make = |_tok: &str| -> AppResult<Arc<dyn KookClient>> { Ok(client.clone()) };
    let mut sink = KookSink::default();
    let snap = SystemSnapshot {
        processes: vec![lol_proc()],
        music: None,
    };
    let r1 = sink
        .sync_with(
            kook_ready("t1", "s1"),
            ActivityPrefs::default(),
            &[],
            &snap,
            Instant::now(),
            make,
        )
        .await;
    assert_eq!(r1.published.as_deref(), Some("正在玩 英雄联盟"));

    let wrong_ready = sink.take_clear_and_reset(kook_ready("t2", "s2"), make);
    assert!(wrong_ready.is_none());
    assert!(sink.has_loaded_catalog_for("t1"));

    let wrong_disc =
        sink.take_clear_and_reset(KookAuthState::Disconnected { token: "t2".into() }, make);
    assert!(wrong_disc.is_none());
    assert!(sink.has_loaded_catalog_for("t1"));

    let matched = sink.take_clear_and_reset(kook_ready("t1", "s1"), make);
    assert!(matched.is_some());
    let (_, sid, had_game, had_music) = matched.unwrap();
    assert_eq!((sid.as_str(), had_game, had_music), ("s1", true, false));
    assert!(!sink.has_loaded_catalog_for("t1"));

    let (rt, _stop_rx) =
        super::ActivityRuntime::new(crate::activity::store::ActivityStoreData::default());
    {
        let mut guard = rt.kook.lock().await;
        let _ = guard
            .sync_with(
                kook_ready("t1", "s1"),
                ActivityPrefs::default(),
                &[],
                &snap,
                Instant::now(),
                make,
            )
            .await;
    }
    rt.status.lock().unwrap().kook_published = Some("正在玩 英雄联盟".into());
    rt.active_game_processes.lock().unwrap().kook = Some("leagueclientux".into());

    let out = rt
        .clear_kook_on_logout_with(
            || (Some("t2".into()), Some("s2".into()), true, "done"),
            make,
        )
        .await;
    assert_eq!(out, "done");
    assert!(!rt.kook.lock().await.has_loaded_catalog_for("t1"));
    assert_eq!(rt.status.lock().unwrap().kook_published, None);
    assert_eq!(rt.active_game_processes.lock().unwrap().kook, None);
    assert!(!client.calls().iter().any(|c| c == "game:0:s2"));
}
