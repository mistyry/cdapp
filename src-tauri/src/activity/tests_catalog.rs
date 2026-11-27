use std::sync::Arc;

use serde_json::json;
use tokio::sync::Notify;

use super::catalog::{KookGameCatalog, KookGameEntry};
use super::ops::{ActivityHost, ensure_kook_catalog_if_needed};
use super::sync::test_support::MockKookClient;
use super::tests::TestHost;
use crate::error::AppError;

fn custom_entry(id: i64, proc_name: &str, name: &str) -> KookGameEntry {
    KookGameEntry::from_value(&json!({
        "id": id,
        "name": name,
        "type": 1,
        "activity_shown": true,
        "hidden": false,
        "process_name": [proc_name],
        "created_at": 100
    }))
    .unwrap()
}

fn games_payload() -> serde_json::Value {
    json!([{
        "id": 601,
        "name": "云端项",
        "type": 1,
        "activity_shown": true,
        "hidden": false,
        "process_name": ["demo"],
        "created_at": 50
    }])
}

#[tokio::test]
async fn write_catalog_retries_once_on_concurrent_mutation_and_fails_on_second_race() {
    let host = Arc::new(TestHost::new(Some("tok1"), Vec::new()));
    let client = MockKookClient::with_games(games_payload());
    let entered = Arc::new(Notify::new());
    let gate = Arc::new(Notify::new());
    *client.games_entered.lock().unwrap() = Some(entered.clone());
    *client.games_gate.lock().unwrap() = Some(gate.clone());
    host.set_client("tok1", client.clone());

    let h = Arc::clone(&host);
    let task =
        tokio::spawn(async move { ensure_kook_catalog_if_needed(h.as_ref(), "tok1", false).await });

    entered.notified().await;
    host.rt.kook.lock().await.upsert_catalog_entry(
        "tok1",
        "other",
        custom_entry(602, "other", "并发1"),
    );
    *client.games_gate.lock().unwrap() = None;
    gate.notify_one();

    task.await.unwrap().unwrap();
    assert_eq!(client.calls(), vec!["games", "games"]);
    assert!(host.rt.kook.lock().await.has_loaded_catalog_for("tok1"));

    let host2 = Arc::new(TestHost::new(Some("tok1"), Vec::new()));
    let client2 = MockKookClient::with_games(games_payload());
    let entered2 = Arc::new(Notify::new());
    let gate2 = Arc::new(Notify::new());
    *client2.games_entered.lock().unwrap() = Some(entered2.clone());
    *client2.games_gate.lock().unwrap() = Some(gate2.clone());
    host2.set_client("tok1", client2.clone());

    let h2 = Arc::clone(&host2);
    let task2 =
        tokio::spawn(
            async move { ensure_kook_catalog_if_needed(h2.as_ref(), "tok1", false).await },
        );

    entered2.notified().await;
    host2.rt.kook.lock().await.upsert_catalog_entry(
        "tok1",
        "other",
        custom_entry(603, "other", "并发A"),
    );
    gate2.notify_one();

    entered2.notified().await;
    host2.rt.kook.lock().await.upsert_catalog_entry(
        "tok1",
        "other",
        custom_entry(604, "other", "并发B"),
    );
    gate2.notify_one();

    let err = task2.await.unwrap().unwrap_err();
    assert!(err.to_string().contains("游戏目录正在更新"));
    assert_eq!(client2.calls(), vec!["games", "games"]);
}

#[tokio::test]
async fn write_catalog_handles_token_switch_bg_install_and_blocked_token() {
    let host_sw = Arc::new(TestHost::new(Some("tokA"), Vec::new()));
    let client_sw = MockKookClient::with_games(games_payload());
    let entered_sw = Arc::new(Notify::new());
    let gate_sw = Arc::new(Notify::new());
    *client_sw.games_entered.lock().unwrap() = Some(entered_sw.clone());
    *client_sw.games_gate.lock().unwrap() = Some(gate_sw.clone());
    host_sw.set_client("tokA", client_sw.clone());

    let h_sw = Arc::clone(&host_sw);
    let t_sw =
        tokio::spawn(
            async move { ensure_kook_catalog_if_needed(h_sw.as_ref(), "tokA", false).await },
        );
    entered_sw.notified().await;
    host_sw.set_token(Some("tokB"));
    gate_sw.notify_one();
    let err_sw = t_sw.await.unwrap().unwrap_err();
    assert!(err_sw.to_string().contains("登录状态已变更"));
    assert_eq!(client_sw.calls(), vec!["games"]);
    assert!(!host_sw.rt.kook.lock().await.has_loaded_catalog_for("tokA"));

    let host_bg = Arc::new(TestHost::new(Some("tok1"), Vec::new()));
    let client_bg = MockKookClient::with_games(games_payload());
    let entered_bg = Arc::new(Notify::new());
    let gate_bg = Arc::new(Notify::new());
    *client_bg.games_entered.lock().unwrap() = Some(entered_bg.clone());
    *client_bg.games_gate.lock().unwrap() = Some(gate_bg.clone());
    host_bg.set_client("tok1", client_bg.clone());

    let h_bg = Arc::clone(&host_bg);
    let t_bg =
        tokio::spawn(
            async move { ensure_kook_catalog_if_needed(h_bg.as_ref(), "tok1", false).await },
        );
    entered_bg.notified().await;
    host_bg
        .rt
        .kook
        .lock()
        .await
        .install_catalog("tok1", KookGameCatalog::from_raw(&games_payload()));
    gate_bg.notify_one();
    t_bg.await.unwrap().unwrap();
    assert_eq!(client_bg.calls(), vec!["games"]);

    let host_blk = TestHost::new(Some("tokX"), Vec::new());
    let client_blk = MockKookClient::with_games(games_payload());
    host_blk.set_client("tokX", client_blk.clone());
    host_blk
        .rt
        .kook
        .lock()
        .await
        .trip_unauthorized("tokX", "bg 401");
    let err_blk = ensure_kook_catalog_if_needed(&host_blk, "tokX", false)
        .await
        .unwrap_err();
    assert!(matches!(err_blk, AppError::Unauthorized(_)));
    assert_eq!(client_blk.calls(), Vec::<String>::new());
    assert_eq!(host_blk.kook_token(), None);
    assert_eq!(
        host_blk.expired_calls(),
        vec![("tokX".into(), "登录已失效".into(), false)]
    );
}
