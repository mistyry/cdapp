use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;

use super::kook::{KookAuthState, KookClient, KookSink};
use super::oopz::{OopzClient, OopzSink};
use super::test_support::{
    MockKookClient, MockOopzClient, kook_games_json, kook_ready, lol_proc, mk_proc, oopz_creds,
    oopz_games_json,
};
use crate::activity::catalog::{KookGameCatalog, KookGameEntry};
use crate::activity::collector::SystemSnapshot;
use crate::activity::store::{ActivityPrefs, CustomActivityRule};
use crate::error::{AppError, AppResult};

fn rule(proc_name: &str, display_name: &str, hidden: bool, updated_at: i64) -> CustomActivityRule {
    CustomActivityRule {
        process_name: proc_name.into(),
        display_name: display_name.into(),
        hidden,
        updated_at,
    }
}

#[tokio::test]
async fn kook_lazy_syncs_unhides_renames_with_ws_refresh_and_falls_back() {
    let client = MockKookClient::with_games(kook_games_json());
    let make = |_tok: &str| -> AppResult<Arc<dyn KookClient>> { Ok(client.clone()) };
    let mut sink = KookSink::default();
    let prefs = ActivityPrefs::default();
    let t0 = Instant::now();

    let pre_entry = KookGameEntry::from_value(&json!({
        "id": 8888,
        "name": "预插条目",
        "type": 1,
        "process_name": ["other"],
        "activity_shown": true,
        "hidden": false,
        "created_at": 1
    }))
    .unwrap();
    sink.upsert_catalog_entry("t1", "other", pre_entry);
    assert!(sink.needs_catalog_for("t1"));

    client.next_upsert_hidden.lock().unwrap().push_back(true);
    let snap = SystemSnapshot {
        processes: vec![lol_proc(), mk_proc("myprobe", "Probe")],
        music: None,
    };
    let rules = vec![rule("myprobe", "自定义测试", false, 200)];

    let r1 = sink
        .sync_with(kook_ready("t1", "s1"), prefs, &rules, &snap, t0, make)
        .await;
    assert_eq!(r1.matched_game.as_deref(), Some("自定义测试"));
    assert_eq!(r1.published_game_process.as_deref(), Some("myprobe"));
    assert_eq!(r1.published.as_deref(), Some("正在玩 自定义测试"));
    assert_eq!(
        client.calls(),
        vec![
            "games",
            "upsert:myprobe:自定义测试",
            "hide:9000:false",
            "game:9000:s1",
        ]
    );

    let renamed = vec![rule("myprobe", "激活态改名", false, 300)];
    let r2 = sink
        .sync_with(kook_ready("t1", "s1"), prefs, &renamed, &snap, t0, make)
        .await;
    assert_eq!(r2.published.as_deref(), Some("正在玩 激活态改名"));
    assert_eq!(
        client.calls()[4..],
        vec!["upsert:myprobe:激活态改名", "game:0:s1", "game:9000:s1"]
    );

    sink.set_catalog_hidden("t1", "myprobe", &[9000], true);
    let hidden_rules = vec![rule("myprobe", "激活态改名", true, 300)];
    let r3 = sink
        .sync_with(
            kook_ready("t1", "s1"),
            prefs,
            &hidden_rules,
            &snap,
            t0,
            make,
        )
        .await;
    assert_eq!(r3.matched_game.as_deref(), Some("英雄联盟"));
    assert_eq!(r3.published.as_deref(), Some("正在玩 英雄联盟"));
    assert_eq!(client.calls().last().map(String::as_str), Some("game:3:s1"));

    sink.remove_catalog_entries("t1", "myprobe", &[9000]);
    let snap_only_probe = SystemSnapshot {
        processes: vec![mk_proc("myprobe", "Probe")],
        music: None,
    };
    let r4 = sink
        .sync_with(
            kook_ready("t1", "s1"),
            prefs,
            &[],
            &snap_only_probe,
            t0,
            make,
        )
        .await;
    assert_eq!(r4.published, None);
    assert_eq!(r4.published_game_process, None);
    assert_eq!(client.calls().last().map(String::as_str), Some("game:0:s1"));
}

#[tokio::test]
async fn kook_active_rename_clear_and_repost_errors_recover_cleanly() {
    let client = MockKookClient::with_games(json!([{
        "id": 9100,
        "name": "原名",
        "type": 1,
        "game_type": 0,
        "activity_shown": true,
        "hidden": false,
        "process_name": ["demo"],
        "created_at": 100
    }]));
    let make = |_tok: &str| -> AppResult<Arc<dyn KookClient>> { Ok(client.clone()) };
    let mut sink = KookSink::default();
    let prefs = ActivityPrefs::default();
    let snap = SystemSnapshot {
        processes: vec![mk_proc("demo", "Demo")],
        music: None,
    };
    let t0 = Instant::now();

    let r1 = sink
        .sync_with(
            kook_ready("t1", "s1"),
            prefs,
            &[rule("demo", "原名", false, 100)],
            &snap,
            t0,
            make,
        )
        .await;
    assert_eq!(r1.published.as_deref(), Some("正在玩 原名"));

    client
        .upsert_ids
        .lock()
        .unwrap()
        .insert("demo".into(), 9100);
    client
        .next_game_err
        .lock()
        .unwrap()
        .push_back(AppError::Other("clear fail".into()));
    let renamed = vec![rule("demo", "新名", false, 200)];
    let r2 = sink
        .sync_with(kook_ready("t1", "s1"), prefs, &renamed, &snap, t0, make)
        .await;
    assert_eq!(r2.published.as_deref(), Some("正在玩 原名"));

    client
        .next_game_err
        .lock()
        .unwrap()
        .push_back(AppError::Other("repost fail".into()));
    let _ = sink
        .sync_with(kook_ready("t1", "s1"), prefs, &renamed, &snap, t0, make)
        .await;
    client.next_game_err.lock().unwrap().clear();

    let calls_before_retry = client.calls().len();
    let r3 = sink
        .sync_with(kook_ready("t1", "s1"), prefs, &renamed, &snap, t0, make)
        .await;
    assert_eq!(r3.published.as_deref(), Some("正在玩 新名"));
    assert_eq!(
        client.calls()[calls_before_retry..],
        vec!["game:0:s1", "game:9100:s1"]
    );
}

#[tokio::test]
async fn kook_active_rename_repost_failure_keeps_last_game_cleared_for_retry() {
    let client = MockKookClient::with_games(json!([{
        "id": 9200,
        "name": "旧名",
        "type": 1,
        "game_type": 0,
        "activity_shown": true,
        "hidden": false,
        "process_name": ["demo"],
        "created_at": 100
    }]));
    let make = |_tok: &str| -> AppResult<Arc<dyn KookClient>> { Ok(client.clone()) };
    let mut sink = KookSink::default();
    let prefs = ActivityPrefs::default();
    let snap = SystemSnapshot {
        processes: vec![mk_proc("demo", "Demo")],
        music: None,
    };
    let t0 = Instant::now();

    let _ = sink
        .sync_with(
            kook_ready("t1", "s1"),
            prefs,
            &[rule("demo", "旧名", false, 100)],
            &snap,
            t0,
            make,
        )
        .await;

    sink.upsert_catalog_entry(
        "t1",
        "demo",
        KookGameEntry::from_value(&json!({
            "id": 9200,
            "name": "改后名",
            "type": 1,
            "game_type": 0,
            "activity_shown": true,
            "hidden": false,
            "process_name": ["demo"],
            "created_at": 200
        }))
        .unwrap(),
    );

    client
        .next_activate_err
        .lock()
        .unwrap()
        .push_back(AppError::Other("repost fail".into()));

    let renamed = vec![rule("demo", "改后名", false, 200)];
    let r_fail = sink
        .sync_with(kook_ready("t1", "s1"), prefs, &renamed, &snap, t0, make)
        .await;
    assert_eq!(r_fail.published, None);
    assert_eq!(r_fail.published_game_process, None);
    assert_eq!(
        client.calls(),
        vec!["games", "game:9200:s1", "game:0:s1", "game:9200:s1"]
    );

    let r_retry = sink
        .sync_with(kook_ready("t1", "s1"), prefs, &renamed, &snap, t0, make)
        .await;
    assert_eq!(r_retry.published.as_deref(), Some("正在玩 改后名"));
    assert_eq!(r_retry.published_game_process.as_deref(), Some("demo"));
}

#[tokio::test]
async fn kook_cloud_custom_excludes_music_system_and_local_hidden_plus_backoff() {
    let client = MockKookClient::with_games(json!([
        {
            "id": 9300,
            "name": "云端条目",
            "type": 1,
            "game_type": 0,
            "activity_shown": true,
            "hidden": false,
            "process_name": ["cloudapp"],
            "created_at": 100
        },
        {
            "id": 9301,
            "name": "云端音乐误绑",
            "type": 1,
            "game_type": 0,
            "activity_shown": true,
            "hidden": false,
            "process_name": ["cloudmusic.exe"],
            "created_at": 500
        },
        {
            "id": 9302,
            "name": "云端系统误绑",
            "type": 1,
            "game_type": 0,
            "activity_shown": true,
            "hidden": false,
            "process_name": ["explorer.exe"],
            "created_at": 600
        }
    ]));
    let make = |_tok: &str| -> AppResult<Arc<dyn KookClient>> { Ok(client.clone()) };
    let mut sink = KookSink::default();
    let prefs = ActivityPrefs::default();
    let t0 = Instant::now();

    let snap_excluded = SystemSnapshot {
        processes: vec![
            mk_proc("cloudapp", "Cloud"),
            mk_proc("cloudmusic", "Music"),
            mk_proc("explorer", "Desktop"),
        ],
        music: None,
    };
    let r_hidden = sink
        .sync_with(
            kook_ready("t1", "s1"),
            prefs,
            &[rule("cloudapp", "云端条目", true, 150)],
            &snap_excluded,
            t0,
            make,
        )
        .await;
    assert_eq!(r_hidden.published, None);

    client
        .next_upsert_err
        .lock()
        .unwrap()
        .push_back(AppError::Other("rate".into()));
    let snap_new = SystemSnapshot {
        processes: vec![mk_proc("newapp", "New")],
        music: None,
    };
    let rules = vec![rule("newapp", "新应用", false, 200)];
    let _ = sink
        .sync_with(kook_ready("t1", "s1"), prefs, &rules, &snap_new, t0, make)
        .await;
    let count_after_fail = client.calls().len();
    let _ = sink
        .sync_with(
            kook_ready("t1", "s1"),
            prefs,
            &rules,
            &snap_new,
            t0 + Duration::from_secs(30),
            make,
        )
        .await;
    assert_eq!(client.calls().len(), count_after_fail);

    let r_after_backoff = sink
        .sync_with(
            kook_ready("t1", "s1"),
            prefs,
            &rules,
            &snap_new,
            t0 + Duration::from_secs(61),
            make,
        )
        .await;
    assert_eq!(r_after_backoff.published.as_deref(), Some("正在玩 新应用"));
}

fn cloud_entry(
    id: i64,
    name: &str,
    proc_name: &str,
    hidden: bool,
    created_at: i64,
) -> serde_json::Value {
    json!({
        "id": id,
        "name": name,
        "type": 1,
        "activity_shown": true,
        "hidden": hidden,
        "process_name": [proc_name],
        "created_at": created_at
    })
}

#[tokio::test]
async fn oopz_custom_rule_priority_cloud_passthrough_and_kook_logout_stop() {
    let client = MockOopzClient::with_catalog(oopz_games_json());
    let make = |_c: &_| -> AppResult<Arc<dyn OopzClient>> { Ok(client.clone()) };
    let mut oopz = OopzSink::default();
    let mut kook = KookSink::default();
    let prefs = ActivityPrefs::default();
    let t0 = Instant::now();

    let catalog = KookGameCatalog::from_raw(&json!([
        cloud_entry(9401, "旧云端名", "cloudonly.exe", false, 100),
        cloud_entry(9402, "新云端名", r"C:\Apps\CloudOnly.EXE", false, 250),
        cloud_entry(9403, "云端已隐藏", "cloudhidden", true, 900),
        cloud_entry(9404, "云端音乐过滤", "cloudmusic.exe", false, 950),
        cloud_entry(9405, "本地覆盖目标", "myprobe", false, 999),
    ]));
    kook.install_catalog("t1", catalog);

    let local_rules = vec![rule("myprobe", "本地优先", false, 50)];
    let cloud_rules = kook.oopz_cloud_custom_rules(&local_rules);
    assert_eq!(cloud_rules.len(), 1);
    assert_eq!(cloud_rules[0].process_name, "cloudonly");
    assert_eq!(cloud_rules[0].display_name, "新云端名");
    assert_eq!(cloud_rules[0].updated_at, 250);

    let snap = SystemSnapshot {
        processes: vec![
            lol_proc(),
            mk_proc("cloudonly", "CloudOnly"),
            mk_proc("myprobe", "Probe"),
        ],
        music: None,
    };

    let r1 = oopz
        .sync_with(
            Some(oopz_creds("u1", "sig1")),
            prefs,
            &local_rules,
            &cloud_rules,
            &snap,
            t0,
            make,
        )
        .await;
    assert_eq!(r1.published.as_deref(), Some("正在玩 本地优先"));
    assert_eq!(r1.published_game_process.as_deref(), Some("myprobe"));

    let local_hidden = vec![rule("myprobe", "本地优先", true, 50)];
    let cloud_after_hide = kook.oopz_cloud_custom_rules(&local_hidden);
    let r2 = oopz
        .sync_with(
            Some(oopz_creds("u1", "sig1")),
            prefs,
            &local_hidden,
            &cloud_after_hide,
            &snap,
            t0 + Duration::from_secs(5),
            make,
        )
        .await;
    assert_eq!(r2.published.as_deref(), Some("正在玩 新云端名"));
    assert_eq!(r2.published_game_process.as_deref(), Some("cloudonly"));
    assert_eq!(
        client.calls().last().map(String::as_str),
        Some("save:GAME:新云端名:none::")
    );

    let _ = kook.take_clear_and_reset(KookAuthState::LoggedOut, |_| {
        Err(AppError::Other("x".into()))
    });
    let cloud_after_logout = kook.oopz_cloud_custom_rules(&local_hidden);
    assert_eq!(cloud_after_logout, Vec::<CustomActivityRule>::new());

    let r3 = oopz
        .sync_with(
            Some(oopz_creds("u1", "sig1")),
            prefs,
            &local_hidden,
            &cloud_after_logout,
            &snap,
            t0 + Duration::from_secs(10),
            make,
        )
        .await;
    assert_eq!(r3.published.as_deref(), Some("正在玩 英雄联盟"));
    assert_eq!(r3.published_game_process.as_deref(), Some("leagueclientux"));
    assert_eq!(
        client.calls().last().map(String::as_str),
        Some("save:GAME:英雄联盟:35582::")
    );
}

#[test]
fn kook_blocked_token_hides_catalog_and_custom_lookups() {
    let mut sink = KookSink::default();
    sink.install_catalog(
        "t1",
        KookGameCatalog::from_raw(&json!([cloud_entry(9501, "阻断测试", "blkapp", true, 100)])),
    );
    assert!(sink.catalog_for_token(Some("t1")).is_some());
    assert_eq!(sink.find_custom_ids_for_token("t1", "blkapp"), vec![9501]);
    assert_eq!(
        sink.find_custom_hidden_for_token("t1", "blkapp"),
        Some(true)
    );
    sink.trip_unauthorized("t1", "401");
    assert!(sink.catalog_for_token(Some("t1")).is_none());
    assert_eq!(
        sink.find_custom_ids_for_token("t1", "blkapp"),
        Vec::<i64>::new()
    );
    assert_eq!(sink.find_custom_hidden_for_token("t1", "blkapp"), None);
}
